//! One immutable UI catalog per window. The launcher selects the effective
//! language. No environment, working directory or resource lookup at runtime.
use std::fmt::{Display, Write};

type Message = ((&'static str, &'static str), &'static [&'static str]);
type Fields<'a> = &'a [(&'a str, &'a dyn Display)];

include!(concat!(env!("OUT_DIR"), "/translations.rs"));

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Lang(&'static str);

impl Lang {
    pub fn new(id: &str) -> Option<Self> {
        LANGUAGES
            .iter()
            .find(|item| item.0 == id)
            .map(|item| Self(item.0))
    }

    pub fn id(self) -> &'static str {
        self.0
    }

    fn lookup(self, context: &str, source: &str) -> &'static [&'static str] {
        let entries = messages(self.id());
        entries
            .binary_search_by_key(&(context, source), |entry| entry.0)
            .map_or(&[], |index| entries[index].1)
    }

    pub fn tr(self, source: &'static str) -> &'static str {
        self.ctx("", source)
    }

    pub fn ctx(self, context: &str, source: &'static str) -> &'static str {
        self.lookup(context, source)
            .first()
            .copied()
            .unwrap_or(source)
    }

    pub fn fmt(self, source: &'static str, fields: Fields<'_>) -> String {
        self.ctx_fmt("", source, fields)
    }

    pub fn ctx_fmt(self, context: &str, source: &'static str, fields: Fields<'_>) -> String {
        render(self.ctx(context, source), None, fields)
    }

    pub fn plural(self, one: &str, many: &str, n: usize) -> String {
        self.ctx_plural("", one, many, n)
    }

    pub fn ctx_plural(self, context: &str, one: &str, many: &str, n: usize) -> String {
        self.ctx_plural_fmt(context, one, many, n, &[])
    }

    pub fn plural_fmt(self, one: &str, many: &str, n: usize, fields: Fields<'_>) -> String {
        self.ctx_plural_fmt("", one, many, n, fields)
    }

    pub fn ctx_plural_fmt(
        self,
        context: &str,
        one: &str,
        many: &str,
        n: usize,
        fields: Fields<'_>,
    ) -> String {
        let text = self
            .lookup(context, one)
            .get(plural_index(self.id(), n))
            .copied()
            .unwrap_or(if n == 1 { one } else { many });
        render(text, Some(n), fields)
    }

    pub fn decimal(self, exact: &str) -> String {
        exact.replace('.', self.ctx("decimal separator", "."))
    }
}

// Inspect the template only. Inserted text can itself contain braces, even
// the exact name of another field.
fn render(mut text: &str, count: Option<usize>, fields: Fields<'_>) -> String {
    let mut result = String::with_capacity(text.len());
    while let Some((prefix, rest)) = text.split_once('{') {
        let (key, suffix) = rest.split_once('}').expect("Unclosed message parameter");
        result.push_str(prefix);
        if let ("n", Some(n)) = (key, count) {
            write!(result, "{n}").unwrap();
        } else {
            let (_, value) = fields
                .iter()
                .find(|(name, _)| *name == key)
                .unwrap_or_else(|| panic!("Missing message parameter {key}"));
            write!(result, "{value}").unwrap();
        }
        text = suffix;
    }
    result.push_str(text);
    result
}

#[cfg(test)]
mod tests;
