"""Compile one domain of the shared inventory into immutable Rust tables."""

import argparse
import ast
import gettext
import io
import json
from pathlib import Path
import re
import subprocess


def literal(text):
    # Escape actual controls, never a literal backslash in a translation.
    escaped = text.replace("\\", "\\\\").replace('"', '\\"')
    return '"' + re.sub(r"[\x00-\x1f]", lambda m: f"\\x{ord(m[0]):02x}", escaped) + '"'


def parameters(text):
    fields = re.findall(r"{([a-zA-Z_][a-zA-Z_0-9]*)}", text)
    if re.search(r"[{}]", re.sub(r"{[a-zA-Z_][a-zA-Z_0-9]*}", "", text)):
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


def compile_language(path):
    data = subprocess.check_output(["msgfmt", "--check", "--check-format", "-o", "-", path])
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


def read_inventory(po):
    # The UI must also build independently, without linking the config crate.
    entries = json.loads((po / "LINGUAS.json").read_text(encoding="utf-8"))
    if not isinstance(entries, list):
        raise ValueError("Expected a language list")
    seen = set()
    for entry in entries:
        if not isinstance(entry, dict) or set(entry) != {"id", "name"}:
            raise ValueError("Invalid inventory entry")
        code, name = entry["id"], entry["name"]
        if (not isinstance(code, str) or len(code) > 63
                or not re.fullmatch(r"[A-Za-z]{2,3}(?:[-_][A-Za-z0-9]{1,8})*", code)
                or not isinstance(name, str) or not name.strip()):
            raise ValueError(f"Invalid language: {entry!r}")
        key = code.lower().replace("_", "-")
        if key in seen:
            raise ValueError(f"Duplicate language: {code}")
        seen.add(key)
    if not any(entry["id"] == "en" for entry in entries):
        raise ValueError("Missing English source")
    return entries


def main(domain, po, out):
    inventory = read_inventory(po)
    languages, messages, rules = [], [], []
    for entry in inventory:
        code = entry["id"]
        identity = literal(code)
        languages.append(f"({identity}, {literal(entry['name'])}),")
        if code == "en":
            continue
        catalog, rule = compile_language(po / code / f"panel-{domain}.po")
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
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("domain", choices=("rust", "ui"))
    parser.add_argument("po", type=Path)
    parser.add_argument("output_dir", type=Path)
    args = parser.parse_args()
    main(args.domain, args.po, args.output_dir / "translations.rs")
