//! Patch existing TOML in place. Recheck the serialized result before any I/O.
use super::decode::{default_label, parse};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, TableLike, Value};
use toml_parser::{Source, lexer::TokenKind};
use volume_scout_core::{Inheritance, MemberPreference, Preferences};

pub(super) fn render(source: Option<&str>, next: &Preferences) -> Option<String> {
    let original = source.unwrap_or_default();
    let mut doc = original.parse::<DocumentMut>().ok()?;
    if source.is_none() {
        doc["version"] = toml_edit::value(1);
    }
    patch(&mut doc, next);
    let mut output = doc.to_string();
    retain_comments(original, &mut output);
    // Table positions can conflict with the requested order after a move.
    // In that case rebuild the structure and retain the original comments.
    if output.len() > super::storage::MAX_BYTES {
        return Some(output);
    }
    if !matches(&output, next) {
        let mut doc = DocumentMut::new();
        doc["version"] = toml_edit::value(1);
        patch(&mut doc, next);
        output = doc.to_string();
        retain_comments(original, &mut output);
        if !matches(&output, next) {
            return None;
        }
    }
    Some(output)
}

fn matches(output: &str, next: &Preferences) -> bool {
    parse(Path::new(""), output.as_bytes()).is_ok_and(|p| p == *next)
}

fn comments(text: &str) -> impl Iterator<Item = &str> {
    Source::new(text)
        .lex()
        .filter(|t| t.kind() == TokenKind::Comment)
        .map(|t| &text[t.span().start()..t.span().end()])
}

// Keep each occurrence, including comments attached to deleted settings.
// The TOML lexer distinguishes comments from hashes inside quoted strings.
fn retain_comments(original: &str, output: &mut String) {
    let mut counts = HashMap::new();
    for c in comments(output) {
        *counts.entry(c).or_insert(0usize) += 1;
    }
    let mut trailing = String::new();
    for c in comments(original) {
        if let Some(n) = counts.get_mut(c)
            && *n > 0
        {
            *n -= 1;
        } else {
            trailing.push_str(c);
            trailing.push('\n');
        }
    }
    if !trailing.is_empty() {
        if !output.ends_with('\n') {
            output.push('\n');
        }
        output.push_str(&trailing);
    }
}

fn patch(doc: &mut DocumentMut, prefs: &Preferences) {
    if prefs.suspended || doc.contains_key("protection") {
        let table = doc
            .entry("protection")
            .or_insert(toml_edit::table())
            .as_table_like_mut()
            .unwrap();
        flag(table, "suspended", prefs.suspended);
    }
    if prefs.applications.is_empty() {
        doc.remove("applications");
        return;
    }
    let mut implicit = Table::new();
    implicit.set_implicit(true);
    let apps = doc
        .entry("applications")
        .or_insert(Item::Table(implicit))
        .as_table_like_mut()
        .unwrap();
    let keys: HashSet<_> = prefs.applications.iter().map(|a| a.key.as_str()).collect();
    let removed: Vec<_> = apps
        .iter()
        .filter(|(key, _)| !keys.contains(key))
        .map(|(key, _)| key.to_owned())
        .collect();
    for key in removed {
        apps.remove(&key);
    }
    for app in &prefs.applications {
        if !apps.contains_key(&app.key) {
            apps.insert(&app.key, toml_edit::table());
        }
        let t = apps.get_mut(&app.key).unwrap().as_table_like_mut().unwrap();
        string(t, "name", app.label.as_deref());
        flag(t, "favorite", app.favorite);
        flag(t, "protected", app.protection.enabled);
        let gain = app.protection.custom_gain;
        let current = t
            .get("gain")
            .and_then(|i| i.as_float().or_else(|| i.as_integer().map(|n| n as f64)));
        if gain != current {
            set(t, "gain", gain.map(Value::from));
        }

        // Avoid attaching old identity comments to a different member.
        let unchanged = t.get("identities").is_some_and(|list| {
            list.get(app.members.len()).is_none()
                && app.members.iter().enumerate().all(|(i, m)| {
                    let p = m.criteria.properties();
                    list.get(i).is_some_and(|row| {
                        [("name", p.name), ("binary", p.binary), ("app_id", p.app_id)]
                            .iter()
                            .all(|(key, value)| row.get(key).and_then(Item::as_str) == *value)
                    })
                })
        });
        if !unchanged {
            let mut list = ArrayOfTables::new();
            for member in &app.members {
                let mut row = Table::new();
                let p = member.criteria.properties();
                string(&mut row, "app_id", p.app_id);
                string(&mut row, "name", p.name);
                string(&mut row, "binary", p.binary);
                member_options(&mut row, member);
                list.push(row);
            }
            t.insert("identities", Item::ArrayOfTables(list));
        } else {
            let list = t.get_mut("identities").unwrap();
            for (i, member) in app.members.iter().enumerate() {
                member_options(list[i].as_table_like_mut().unwrap(), member);
            }
        }
    }
}

fn member_options(t: &mut dyn TableLike, m: &MemberPreference) {
    if m.label != default_label(m.criteria.properties()) || t.contains_key("label") {
        string(t, "label", Some(&m.label));
    }
    flag(t, "excluded", m.inheritance == Inheritance::Exclude);
}

fn flag(t: &mut dyn TableLike, key: &str, value: bool) {
    if t.get(key).and_then(Item::as_bool).unwrap_or(false) != value {
        set(t, key, Some(Value::from(value)));
    }
}
fn string(t: &mut dyn TableLike, key: &str, value: Option<&str>) {
    if t.get(key).and_then(Item::as_str) != value {
        set(t, key, value.map(Value::from));
    }
}
fn set(t: &mut dyn TableLike, key: &str, value: Option<Value>) {
    let Some(mut value) = value else {
        t.remove(key);
        return;
    };
    if let Some(old) = t.get_mut(key).and_then(Item::as_value_mut) {
        *value.decor_mut() = old.decor().clone();
        *old = value;
    } else {
        t.insert(key, Item::Value(value));
    }
}
