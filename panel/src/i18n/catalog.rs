//! Locale resolution and immutable gettext catalogs. No process-global locale
//! changes: the worker, the inspector and the frontend share one session ID.
include!(concat!(env!("OUT_DIR"), "/translations.rs"));

type Message = ((&'static str, &'static str), &'static [&'static str]);

fn translations(id: &str, context: &str, source: &str) -> &'static [&'static str] {
    let entries = messages(id);
    entries
        .binary_search_by(|entry| entry.0.cmp(&(context, source)))
        .map_or(&[], |index| entries[index].1)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Lang(&'static str);

pub(crate) const EN: Lang = Lang("en");
#[cfg(test)]
pub(crate) const FR: Lang = Lang("fr");

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub(crate) struct Language {
    pub id: &'static str,
    pub name: &'static str,
}

pub(crate) fn inventory() -> impl Iterator<Item = Language> {
    LANGUAGES.iter().map(|&(id, name)| Language { id, name })
}

impl Lang {
    pub fn id(self) -> &'static str {
        self.0
    }

    pub fn current() -> Self {
        Self::system(glib::language_names(), &inventory().collect::<Vec<_>>())
    }

    pub(crate) fn preferred(choice: &str, available: &[Language]) -> Option<Self> {
        available
            .iter()
            .find(|l| l.id == choice)
            .map(|l| Self(l.id))
    }

    pub(crate) fn system(
        names: impl IntoIterator<Item = impl AsRef<str>>,
        available: &[Language],
    ) -> Self {
        for name in names {
            let locale = name
                .as_ref()
                .split(['.', '@'])
                .next()
                .unwrap()
                .replace('_', "-");
            if matches!(locale.as_str(), "C" | "POSIX") {
                return EN;
            }
            let mut candidate = locale.as_str();
            loop {
                if let Some(language) = available
                    .iter()
                    .find(|l| l.id.replace('_', "-").eq_ignore_ascii_case(candidate))
                {
                    return Self(language.id);
                }
                let Some((base, _)) = candidate.rsplit_once('-') else {
                    break;
                };
                candidate = base;
            }
        }
        EN
    }

    pub fn tr(self, source: &'static str) -> &'static str {
        self.ctx("", source)
    }

    pub fn ctx(self, context: &str, source: &'static str) -> &'static str {
        translations(self.0, context, source)
            .first()
            .copied()
            .unwrap_or(source)
    }

    pub fn plural(self, one: &'static str, many: &'static str, n: usize) -> &'static str {
        self.ctx_plural("", one, many, n)
    }

    pub fn ctx_plural(
        self,
        context: &str,
        one: &'static str,
        many: &'static str,
        n: usize,
    ) -> &'static str {
        translations(self.0, context, one)
            .get(plural_index(self.0, n))
            .copied()
            .unwrap_or(if n == 1 { one } else { many })
    }

    // Interpolate the template once. Names and other user data can themselves
    // contain braces or strings that look like another parameter.
    pub fn format(self, mut template: &str, fields: &[(&str, String)]) -> String {
        let mut result = String::with_capacity(template.len());
        while let Some((before, rest)) = template.split_once('{') {
            result.push_str(before);
            let Some((key, after)) = rest.split_once('}') else {
                result.push('{');
                template = rest;
                break;
            };
            if let Some((_, value)) = fields.iter().find(|(name, _)| *name == key) {
                result.push_str(value);
            } else {
                debug_assert!(false, "Missing message parameter {key}");
                result.push_str(&template[before.len()..template.len() - after.len()]);
            }
            template = after;
        }
        result.push_str(template);
        result
    }

    pub fn decimal(self, exact: &str) -> String {
        exact.replace('.', self.ctx("decimal separator", "."))
    }

    pub fn date(self, date: &glib::DateTime) -> String {
        const MONTHS: [&str; 12] = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let month = self.ctx("month", MONTHS[date.month() as usize - 1]);
        self.format(
            self.ctx("date", "{month} {day}, {year}"),
            &[
                ("month", month.into()),
                ("day", date.day_of_month().to_string()),
                ("year", date.year().to_string()),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regional_matches_precede_base_and_keep_the_registered_spelling() {
        let languages = [
            Language {
                id: "fr",
                name: "Français",
            },
            Language {
                id: "fr_CA",
                name: "Français canadien",
            },
            Language {
                id: "pt-BR",
                name: "Português",
            },
        ];
        for (system, expected) in [
            ("fr-CA.UTF-8", "fr_CA"),
            ("fr_BE", "fr"),
            ("pt_BR", "pt-BR"),
            ("de", "pt-BR"),
            ("C.UTF-8", "en"),
        ] {
            assert_eq!(Lang::system([system, "pt-BR"], &languages).id(), expected);
        }
        assert_eq!(Lang::preferred("fr_BE", &languages), None);
    }

    #[test]
    fn catalogs_format_dates_and_full_range_counts_without_reinterpreting_values() {
        let date = glib::DateTime::from_utc(2024, 3, 4, 0, 0, 0.).unwrap();
        assert_eq!(FR.date(&date), "4 mars 2024");
        assert_eq!(EN.date(&date), "March 4, 2024");
        assert_eq!(FR.count(usize::MAX), format!("{} lectures", usize::MAX));
        assert_eq!(
            EN.format(
                "{name} {value}",
                &[("name", "{value}".into()), ("value", "42".into())]
            ),
            "{value} 42"
        );
    }
}
