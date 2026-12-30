use super::*;
use std::{collections::BTreeSet, fs, path::Path, process::Command};
use syn::{Expr, ExprMethodCall, Lit, Token, punctuated::Punctuated, visit::Visit};

#[test]
fn window_catalog_and_fallback() {
    let en = Lang::new("en").unwrap();
    let fr = Lang::new("fr").unwrap();
    for invalid in ["", "system", "../fr", "fr.UTF-8", "fr/"] {
        assert_eq!(Lang::new(invalid), None);
    }
    assert_eq!(fr.id(), "fr");
    assert_eq!(fr.tr("Home"), "Accueil");
    assert_eq!(en.tr("Home"), "Home");
    assert_eq!(fr.ctx("mute", "Unknown"), "Inconnue");
    assert_eq!(fr.ctx("levels", "Unknown"), "Inconnus");
    assert_eq!(fr.ctx("other", "Home"), "Home");
    assert_eq!(fr.tr("Not translated"), "Not translated");
    assert_eq!(fr.decimal("1.000e-9"), "1,000e-9");
    assert_eq!(en.decimal("1.000e-9"), "1.000e-9");
    assert_eq!(fr.plural("{n} hidden", "{n} hidden", 0), "0 masqué");
    assert_eq!(fr.plural("{n} hidden", "{n} hidden", 2), "2 masqués");
    assert_eq!(en.plural("{n} playback", "{n} playbacks", 0), "0 playbacks");
    assert_eq!(fr.plural("{n} thing", "{n} things", 0), "0 things");
    assert_eq!(fr.plural("{n} thing", "{n} things", 1), "1 thing");
    assert_eq!(
        fr.plural("{n} playback", "{n} playbacks", usize::MAX),
        format!("{} flux", usize::MAX)
    );
}

#[test]
fn parameters_are_inserted_only_once() {
    let fr = Lang::new("fr").unwrap();
    assert_eq!(
        fr.fmt(
            "{name} {value} (before)",
            &[("value", &42), ("name", &"A {value} {{")]
        ),
        "A {value} {{ 42 (avant)"
    );
    assert_eq!(
        fr.plural_fmt("{count} event", "{count} events", 2, &[("count", &"1/2")]),
        "1/2 événements"
    );
    assert_eq!(
        fr.fmt(
            "Links · {count} → {count} · Ports changed",
            &[("count", &2)]
        ),
        "Liaisons · 2 → 2 · Ports modifiés"
    );
}

#[test]
fn resource_only_language_and_plural_rules() {
    assert!(
        Command::new("python3")
            .args(["-I", "-B", "src/i18n/resources.py"])
            .status()
            .unwrap()
            .success()
    );
}

fn literal(expr: &Expr) -> String {
    if let Expr::Lit(expr) = expr
        && let Lit::Str(literal) = &expr.lit
    {
        return literal.value();
    }
    panic!("Use a literal catalog key, context or parameter name");
}

fn fields(text: &str) -> BTreeSet<&str> {
    text.split('{')
        .skip(1)
        .map(|s| s.split_once('}').unwrap().0)
        .collect()
}

// Check actual Rust call sites, including nested calls in format! and vec!.
// The compiler independently validates every translated form in every locale.
struct Coverage;

impl Coverage {
    fn check(&self, call: &ExprMethodCall) {
        let method = call.method.to_string();
        if !matches!(
            method.as_str(),
            "tr" | "ctx"
                | "fmt"
                | "ctx_fmt"
                | "plural"
                | "ctx_plural"
                | "plural_fmt"
                | "ctx_plural_fmt"
        ) {
            return;
        }
        let mut args = call.args.iter();
        let context = if method.starts_with("ctx") {
            literal(args.next().unwrap())
        } else {
            String::new()
        };
        let source = literal(args.next().unwrap());
        let forms = Lang::new("fr").unwrap().lookup(&context, &source);
        let expected = fields(&source);
        let mut supplied = BTreeSet::new();
        if method.contains("plural") {
            assert_eq!(fields(&literal(args.next().unwrap())), expected, "{source}");
            args.next().unwrap(); // count
            supplied.insert("n".to_string());
            assert_eq!(forms.len(), 2, "French plural: {context:?} {source:?}");
        } else {
            assert_eq!(forms.len(), 1, "French message: {context:?} {source:?}");
        }
        if method.ends_with("fmt") {
            let Expr::Reference(fields) = args.next().unwrap() else {
                panic!("{source}")
            };
            let Expr::Array(fields) = &*fields.expr else {
                panic!("{source}")
            };
            for field in &fields.elems {
                let Expr::Tuple(pair) = field else {
                    panic!("{source}")
                };
                supplied.insert(literal(&pair.elems[0]));
            }
        }
        for name in expected {
            assert!(supplied.contains(name), "Missing {name} in {source:?}");
        }
    }

    fn scan(&mut self, folder: &Path) {
        for item in fs::read_dir(folder).unwrap() {
            let path = item.unwrap().path();
            if matches!(
                path.file_stem().and_then(|s| s.to_str()),
                Some("i18n" | "bench" | "tests")
            ) {
                continue;
            }
            if path.is_dir() {
                self.scan(&path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let file = syn::parse_file(&fs::read_to_string(path).unwrap()).unwrap();
                self.visit_file(&file);
            }
        }
    }
}

impl<'ast> Visit<'ast> for Coverage {
    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        self.check(call);
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if let Ok(args) = mac.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated) {
            for arg in args {
                self.visit_expr(&arg);
            }
        }
    }
}

#[test]
fn catalog_format_and_coverage() {
    Coverage.scan(Path::new("src"));
}
