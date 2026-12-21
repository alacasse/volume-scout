use super::{Cause, Diagnostic, Expected};
use std::path::Path;
use toml_edit::{Document, Item, Key, TableLike};
use volume_scout_core::{
    ApplicationPreference, AudioProperties, Criteria, CriteriaError, Inheritance, MemberPreference,
    PreferenceError, Preferences, Protection,
};

fn position(source: &str, offset: usize) -> (usize, usize) {
    let prefix = &source[..source.floor_char_boundary(offset.min(source.len()))];
    (
        prefix.bytes().filter(|&b| b == b'\n').count() + 1,
        prefix.rsplit('\n').next().unwrap().chars().count() + 1,
    )
}

fn start(item: &Item) -> Option<usize> {
    item.span().map(|s| s.start)
}

pub(super) fn parse(path: &Path, bytes: &[u8]) -> Result<Preferences, Vec<Diagnostic>> {
    let source = std::str::from_utf8(bytes).map_err(|e| {
        let mut d = Diagnostic::file(path, Cause::Encoding, Expected::Utf8);
        d.position = Some(position(
            std::str::from_utf8(&bytes[..e.valid_up_to()]).unwrap(),
            e.valid_up_to(),
        ));
        vec![d]
    })?;
    let doc = Document::parse(source).map_err(|e| {
        let mut d = if e.message() == "duplicate key" {
            Diagnostic::file(path, Cause::DuplicateKey, Expected::UniqueKey)
        } else {
            Diagnostic::file(path, Cause::Syntax(e.message().into()), Expected::Toml)
        };
        if let Some(span) = e.span() {
            d.position = Some(position(source, span.start));
            if d.cause == Cause::DuplicateKey {
                d.property = source.get(span).unwrap_or_default().into();
            }
        }
        vec![d]
    })?;
    let mut reader = Reader {
        path,
        source,
        lines: source.match_indices('\n').map(|(i, _)| i + 1).collect(),
        errors: vec![],
        locations: vec![],
    };
    let preferences = reader.read(doc.as_table());
    reader.business_rules(&preferences);
    if reader.errors.is_empty() {
        Ok(preferences)
    } else {
        Err(reader.errors)
    }
}

pub(super) fn validate(path: &Path, prefs: &Preferences) -> Vec<Diagnostic> {
    let mut reader = Reader {
        path,
        source: "",
        lines: vec![],
        errors: vec![],
        locations: vec![],
    };
    reader.business_rules(prefs);
    reader.errors
}

/// Keep original indices even when malformed members are omitted from
/// the temporary snapshot used to find independent Core errors.
struct Location {
    app: Option<usize>,
    gain: Option<usize>,
    members: Vec<(usize, Option<usize>)>,
    malformed_members: bool,
}

struct Reader<'a> {
    path: &'a Path,
    source: &'a str,
    lines: Vec<usize>,
    errors: Vec<Diagnostic>,
    locations: Vec<Location>,
}

const ROOT: &[&str] = &["version", "protection", "applications"];
const APP: &[&str] = &["name", "favorite", "protected", "gain", "identities"];
const MEMBER: &[&str] = &["app_id", "name", "binary", "label", "excluded"];

impl Reader<'_> {
    fn error(&mut self, property: &str, offset: Option<usize>, cause: Cause, expected: Expected) {
        self.errors.push(Diagnostic {
            file: self.path.to_owned(),
            property: property.into(),
            position: offset.map(|n| {
                let line = self.lines.partition_point(|&i| i <= n);
                let start = if line == 0 { 0 } else { self.lines[line - 1] };
                (line + 1, self.source[start..n].chars().count() + 1)
            }),
            cause,
            expected,
        });
    }

    fn keys(&mut self, t: &dyn TableLike, prefix: &str, known: &'static [&'static str]) {
        for (key, item) in t.iter() {
            if !known.contains(&key) {
                let offset = t
                    .key(key)
                    .and_then(Key::span)
                    .map(|s| s.start)
                    .or_else(|| start(item));
                self.error(
                    &format!("{prefix}{}", Key::new(key)),
                    offset,
                    Cause::UnknownKey,
                    Expected::KnownKeys(known),
                );
            }
        }
    }

    fn field<'a, T>(
        &mut self,
        item: Option<&'a Item>,
        path: &str,
        expected: Expected,
        convert: impl FnOnce(&'a Item) -> Option<T>,
    ) -> Option<T> {
        let item = item?;
        let value = convert(item);
        if value.is_none() {
            self.error(
                path,
                start(item),
                Cause::WrongType(item.type_name()),
                expected,
            );
        }
        value
    }

    fn read(&mut self, root: &dyn TableLike) -> Preferences {
        self.keys(root, "", ROOT);
        if let Some(version) = root.get("version") {
            if let Some(n) = self.field(
                Some(version),
                "version",
                Expected::VersionOne,
                Item::as_integer,
            ) && n != 1
            {
                self.error(
                    "version",
                    start(version),
                    Cause::UnsupportedVersion(n),
                    Expected::VersionOne,
                );
            }
        } else {
            self.error("version", Some(0), Cause::Missing, Expected::VersionOne);
        }
        let mut prefs = Preferences::default();
        if let Some(t) = self.field(
            root.get("protection"),
            "protection",
            Expected::Table,
            Item::as_table_like,
        ) {
            self.keys(t, "protection.", &["suspended"]);
            prefs.suspended = self
                .field(
                    t.get("suspended"),
                    "protection.suspended",
                    Expected::Boolean,
                    Item::as_bool,
                )
                .unwrap_or(false);
        }
        if let Some(apps) = self.field(
            root.get("applications"),
            "applications",
            Expected::Table,
            Item::as_table_like,
        ) {
            for (key, item) in apps.iter() {
                let path = format!("applications.{}", Key::new(key));
                // Keep an invalid table's slot so Core indices still refer to
                // the original applications, including duplicate references.
                let empty = toml_edit::Table::new();
                let table = self.field(Some(item), &path, Expected::Table, Item::as_table_like);
                let t = table.unwrap_or(&empty);
                let mut location = Location {
                    app: apps
                        .key(key)
                        .and_then(Key::span)
                        .map(|s| s.start)
                        .or_else(|| start(item)),
                    gain: t.get("gain").and_then(start),
                    members: vec![],
                    malformed_members: table.is_none(),
                };
                self.keys(t, &format!("{path}."), APP);
                let label = self
                    .field(
                        t.get("name"),
                        &format!("{path}.name"),
                        Expected::String,
                        Item::as_str,
                    )
                    .map(String::from);
                let favorite = self
                    .field(
                        t.get("favorite"),
                        &format!("{path}.favorite"),
                        Expected::Boolean,
                        Item::as_bool,
                    )
                    .unwrap_or(false);
                let enabled = self
                    .field(
                        t.get("protected"),
                        &format!("{path}.protected"),
                        Expected::Boolean,
                        Item::as_bool,
                    )
                    .unwrap_or(false);
                let custom_gain = self.field(
                    t.get("gain"),
                    &format!("{path}.gain"),
                    Expected::Gain,
                    |i| i.as_float().or_else(|| i.as_integer().map(|n| n as f64)),
                );
                let mut members = vec![];
                if let Some(list) = t.get("identities") {
                    if !list.is_array() && !list.is_array_of_tables() {
                        self.error(
                            &format!("{path}.identities"),
                            start(list),
                            Cause::WrongType(list.type_name()),
                            Expected::Identities,
                        );
                        location.malformed_members = true;
                    }
                    for (index, member) in (0..).map_while(|i| list.get(i).map(|v| (i, v))) {
                        let field = format!("{path}.identities[{index}]");
                        if let Some(m) = self.member(member, &field) {
                            location.members.push((index, start(member)));
                            members.push(m);
                        } else {
                            location.malformed_members = true;
                        }
                    }
                }
                self.locations.push(location);
                prefs.applications.push(ApplicationPreference {
                    key: key.into(),
                    label,
                    favorite,
                    protection: Protection {
                        enabled,
                        custom_gain,
                    },
                    members,
                });
            }
        }
        prefs
    }

    fn member(&mut self, item: &Item, path: &str) -> Option<MemberPreference> {
        let t = self.field(Some(item), path, Expected::Table, Item::as_table_like)?;
        self.keys(t, &format!("{path}."), MEMBER);
        let excluded = self
            .field(
                t.get("excluded"),
                &format!("{path}.excluded"),
                Expected::Boolean,
                Item::as_bool,
            )
            .unwrap_or(false);
        let label = self.field(
            t.get("label"),
            &format!("{path}.label"),
            Expected::String,
            Item::as_str,
        );
        let before = self.errors.len();
        let [app_id, name, binary] = ["app_id", "name", "binary"].map(|key| {
            self.field(
                t.get(key),
                &format!("{path}.{key}"),
                Expected::String,
                Item::as_str,
            )
        });
        let props = AudioProperties {
            app_id,
            name,
            binary,
        };
        let criteria = match Criteria::new(props) {
            // Never use a weaker conjunction after a type error. Still
            // report empty strings in the other supplied fields.
            Ok(_) | Err(CriteriaError::MissingProperties) if self.errors.len() != before => {
                return None;
            }
            Ok(c) => c,
            Err(CriteriaError::MissingProperties) => {
                self.error(
                    path,
                    start(item),
                    Cause::Criteria(CriteriaError::MissingProperties),
                    Expected::Criterion,
                );
                return None;
            }
            Err(_) => {
                for (key, value, reason) in [
                    ("app_id", app_id, CriteriaError::EmptyAppId),
                    ("name", name, CriteriaError::EmptyName),
                    ("binary", binary, CriteriaError::EmptyBinary),
                ] {
                    if value == Some("") {
                        self.error(
                            &format!("{path}.{key}"),
                            t.get(key).and_then(start),
                            Cause::Criteria(reason),
                            Expected::NonemptyString,
                        );
                    }
                }
                return None;
            }
        };
        Some(MemberPreference {
            label: label.unwrap_or_else(|| default_label(props)).into(),
            criteria,
            inheritance: if excluded {
                Inheritance::Exclude
            } else {
                Inheritance::Inherit
            },
        })
    }

    fn business_rules(&mut self, prefs: &Preferences) {
        use PreferenceError::*;
        for mut error in prefs.validation_errors() {
            let (index, suffix, expected) = match &error {
                EmptyKey { application } => (*application, "", Expected::NonemptyString),
                DuplicateKey { application, .. } => (*application, "", Expected::UniqueApplication),
                EmptyGroup { application } => (*application, ".identities", Expected::Identities),
                InvalidGain { application } => (*application, ".gain", Expected::Gain),
                ProfileOnly { application, .. } => {
                    (*application, ".identities", Expected::Criterion)
                }
                DuplicateCriteria { application, .. } => {
                    (*application, ".identities", Expected::UniqueIdentity)
                }
                MissingCriteria { .. } => unreachable!("only produced by catalog export"),
            };
            let loc = self.locations.get(index);
            let mut property = format!(
                "applications.{}{suffix}",
                Key::new(&prefs.applications[index].key)
            );
            let mut offset = loc.and_then(|l| l.app);
            if let DuplicateCriteria {
                first_application,
                first_member,
                ..
            } = &mut error
                && let Some(first) = self.locations.get(*first_application)
            {
                *first_member = first.members[*first_member].0;
            }
            match &mut error {
                EmptyGroup { .. } if loc.is_some_and(|l| l.malformed_members) => continue,
                InvalidGain { .. } => offset = loc.and_then(|l| l.gain),
                ProfileOnly { member, .. } | DuplicateCriteria { member, .. } => {
                    if let Some(l) = loc {
                        (*member, offset) = l.members[*member];
                    }
                    property.push_str(&format!("[{member}]"));
                }
                _ => {}
            }
            self.error(&property, offset, Cause::Preference(error), expected);
        }
    }
}

pub(super) fn default_label(props: AudioProperties<'_>) -> &str {
    props
        .name
        .or(props.binary)
        .or(props.app_id)
        .expect("validated criteria")
}
