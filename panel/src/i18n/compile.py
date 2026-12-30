"""Compile checked GNU catalogs into immutable Rust tables for headless use."""

import ast
import gettext
import io
import json
from pathlib import Path
import re
import subprocess
import sys


def literal(text):
    # Rust and JSON use different escapes for control characters.
    return re.sub(r"\\u(00[0-9a-f]{2})", r"\\u{\1}", json.dumps(text, ensure_ascii=False))


def parameters(text):
    fields = re.findall(r"{([a-zA-Z_][a-zA-Z_0-9]*)}", text)
    if re.search(r"[{}]", re.sub(r"{\w+}", "", text)):
        raise ValueError(f"Invalid named parameter in {text!r}")
    return set(fields)


def expression(node):
    """Translate only the integer operations accepted in GNU plural rules."""
    if isinstance(node, ast.Name) and node.id == "n":
        return "n"
    if isinstance(node, ast.Constant) and type(node.value) is int:
        return f"{node.value}usize"
    if isinstance(node, ast.IfExp):
        return (f"(if {expression(node.test)} != 0 {{ {expression(node.body)} }}"
                f" else {{ {expression(node.orelse)} }})")
    if isinstance(node, ast.Compare) and len(node.ops) == 1:
        ops = {ast.Eq: "==", ast.NotEq: "!=", ast.Lt: "<", ast.LtE: "<=",
               ast.Gt: ">", ast.GtE: ">="}
        return (f"usize::from({expression(node.left)} {ops[type(node.ops[0])]} "
                f"{expression(node.comparators[0])})")
    if isinstance(node, ast.UnaryOp) and isinstance(node.op, ast.Not):
        return f"usize::from({expression(node.operand)} == 0)"
    if isinstance(node, ast.BoolOp):
        op = {ast.And: " && ", ast.Or: " || "}[type(node.op)]
        return "usize::from(" + op.join(f"{expression(v)} != 0" for v in node.values) + ")"
    if isinstance(node, ast.BinOp):
        op = {ast.Add: "wrapping_add", ast.Sub: "wrapping_sub", ast.Mult: "wrapping_mul",
              ast.Mod: "checked_rem", ast.FloorDiv: "checked_div"}[type(node.op)]
        value = f"{expression(node.left)}.{op}({expression(node.right)})"
        return value + (".unwrap_or(0)" if op.startswith("checked") else "")
    raise ValueError(f"Unsupported plural operation: {ast.dump(node)}")


def plural_rule(catalog):
    forms = catalog.info().get("plural-forms", "nplurals=2; plural=n != 1;")
    rule = re.search(r"\bplural\s*=\s*([^;]+)", forms).group(1)
    # GNUTranslations already validated the rule. Use the same parser as
    # gettext.c2py so ternaries and operator precedence agree with Python.
    source, rest = gettext._parse(gettext._tokenize(rule))
    if rest:
        raise ValueError(rule)
    return expression(ast.parse(source, mode="eval").body)


def compile_language(code):
    path = Path("po") / code / "panel-rust.po"
    data = subprocess.check_output(["msgfmt", "--check", "-o", "-", path])
    catalog = gettext.GNUTranslations(io.BytesIO(data))
    messages = {}
    for key, value in catalog._catalog.items():
        if not key:
            continue
        msgid, index = key if isinstance(key, tuple) else (key, 0)
        context, _, source = msgid.rpartition("\x04")
        if parameters(value) != parameters(source):
            raise ValueError(f"Parameter mismatch in {path}: {msgid!r} -> {value!r}")
        forms = messages.setdefault((context, source), [])
        if index != len(forms):
            raise ValueError(f"Incomplete plural forms for {msgid!r}")
        forms.append(literal(value))
    return messages, plural_rule(catalog)


def main(out):
    inventory = json.loads(Path("po/LINGUAS.json").read_text(encoding="utf-8"))
    languages, messages, rules = [], [], []
    for entry in inventory:
        code = entry["id"]
        identity = literal(code)
        languages.append(f"({identity}, {literal(entry['name'])}),")
        if code == "en":
            continue
        catalog, rule = compile_language(code)
        rules.append(f"{identity} => {rule},")
        messages.append(f"{identity} => &[")
        for (context, source), forms in sorted(catalog.items()):
            messages.append(f"(({literal(context)}, {literal(source)}), &[{', '.join(forms)}]),")
        messages.append("],")
    out.write_text("""
const LANGUAGES: &[(&str, &str)] = &[%s];
fn messages(id: &str) -> &'static [Message] {
    match id { %s _ => &[] }
}
#[allow(unused_parens)]
fn plural_index(id: &str, n: usize) -> usize {
    match id { %s _ => usize::from(n != 1) }
}
""" % tuple("\n".join(rows) for rows in (languages, messages, rules)), encoding="utf-8")


if __name__ == "__main__":
    main(Path(sys.argv[1]) / "translations.rs")
