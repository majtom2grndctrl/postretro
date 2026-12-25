// Validity of the generated Luau declarations, checked with the embedded Luau parser.
// See: context/lib/scripting.md §7

use std::collections::BTreeSet;

use super::*;

/// Type names and singleton types Luau provides, so no declaration introduces them.
const BUILTIN_TYPES: &[&str] = &[
    "any", "boolean", "buffer", "false", "never", "nil", "number", "string", "thread", "true",
    "unknown",
];

/// Rewrite declaration-file syntax as an ordinary module, line for line, so
/// parser errors name the declaration file's own lines. The embedded parser
/// accepts `declare` only behind an option `mlua` does not expose. The emitter
/// writes each `declare function` on one line.
fn as_module(declarations: &str) -> String {
    let mut out = String::new();
    for line in declarations.lines() {
        if let Some(signature) = line.strip_prefix("declare function ") {
            out.push_str(&format!("function {signature} end"));
        } else if let Some(value) = line.strip_prefix("declare ") {
            let (name, ty) = value
                .split_once(':')
                .unwrap_or_else(|| panic!("`declare` without a type: {line}"));
            out.push_str(&format!("type __declared_{name} = {ty}"));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn syntax_error(declarations: &str) -> Option<String> {
    mlua::chunk::Compiler::new()
        .compile(as_module(declarations))
        .err()
        .map(|error| error.to_string())
}

/// Identifiers, `->` and single punctuation characters, with comments and
/// string literals dropped (a string leaves a `"` token behind).
fn tokens(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line.trim_start();
    while let Some(first) = rest.chars().next() {
        if rest.starts_with("--") {
            break;
        }
        let len = if first == '"' {
            out.push("\"");
            rest = &rest[1..];
            rest = &rest[rest.find('"').expect("unterminated string") + 1..];
            rest = rest.trim_start();
            continue;
        } else if first.is_ascii_alphanumeric() || first == '_' {
            rest.find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(rest.len())
        } else if rest.starts_with("->") {
            2
        } else {
            first.len_utf8()
        };
        out.push(&rest[..len]);
        rest = rest[len..].trim_start();
    }
    out
}

/// Type names used but never declared. The parser accepts any identifier as a
/// type, so `T | null` parses; only resolving names rejects it.
fn undeclared_types(declarations: &str) -> BTreeSet<String> {
    let module = as_module(declarations);
    // One token list per declaration, so a generic parameter stays in scope
    // only inside its own.
    let mut statements: Vec<Vec<&str>> = Vec::new();
    for line in module.lines() {
        if ["export type ", "type ", "function "]
            .iter()
            .any(|start| line.starts_with(start))
        {
            statements.push(Vec::new());
        }
        let line_tokens = tokens(line);
        if let Some(statement) = statements.last_mut() {
            statement.extend(line_tokens);
        } else {
            assert!(line_tokens.is_empty(), "code before a declaration: {line}");
        }
    }

    let declared: BTreeSet<&str> = statements
        .iter()
        .filter_map(|statement| {
            let keyword = statement.iter().position(|token| *token == "type")?;
            (keyword <= 1).then(|| statement[keyword + 1])
        })
        .collect();

    let is_name = |token: &str| token.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let mut undeclared = BTreeSet::new();
    for statement in &statements {
        let at = |index: usize| statement.get(index).copied().unwrap_or("");
        let before = |index: usize, by: usize| index.checked_sub(by).map_or("", at);

        // `<` opens a parameter list after a declared name or where no type
        // precedes it (`<T>(T) -> T`); after any other name it opens arguments.
        let mut generics: BTreeSet<&str> = BTreeSet::new();
        for open in (0..statement.len()).filter(|index| at(*index) == "<") {
            if is_name(before(open, 1)) && !matches!(before(open, 2), "type" | "function") {
                continue;
            }
            generics.extend(
                statement[open + 1..]
                    .iter()
                    .take_while(|token| **token != ">")
                    .filter(|token| is_name(token)),
            );
        }

        for (index, name) in statement.iter().copied().enumerate() {
            let is_keyword = matches!(name, "export" | "type" | "function" | "typeof" | "end");
            let is_field_or_parameter = at(index + 1) == ":";
            let is_function_name = before(index, 1) == "function";
            let is_typeof_value = before(index, 1) == "(" && before(index, 2) == "typeof";
            if is_name(name)
                && !is_keyword
                && !is_field_or_parameter
                && !is_function_name
                && !is_typeof_value
                && !generics.contains(name)
                && !declared.contains(name)
                && !BUILTIN_TYPES.contains(&name)
            {
                undeclared.insert(name.to_string());
            }
        }
    }
    undeclared
}

fn full_registry_luau() -> String {
    use crate::scripting::typedef::register_all;
    use postretro_entities::ctx::ScriptCtx;

    let mut registry = PrimitiveRegistry::new();
    register_all(&mut registry, ScriptCtx::new());
    generate_luau(&registry)
}

#[test]
fn generated_luau_parses() {
    assert_eq!(syntax_error(&full_registry_luau()), None);
}

#[test]
fn generated_luau_uses_only_declared_types() {
    assert_eq!(undeclared_types(&full_registry_luau()), BTreeSet::new());
}

/// Regression: patrol points and reposition arcs were emitted as
/// `{number, number}`, which made the whole declaration file unparseable.
#[test]
fn syntax_check_rejects_a_tuple_table_type() {
    for declarations in [
        "export type Arc = {\n  arc: {number, number}?,\n}\n",
        "declare function patrol(points: {{number, number}}): ()\n",
        "declare points: {{number, number}}\n",
    ] {
        assert!(syntax_error(declarations).is_some(), "{declarations}");
        let valid = declarations.replace("{number, number}", "{number}");
        assert_eq!(syntax_error(&valid), None, "{valid}");
    }
}

/// Regression: `setLightAnimation` took `LightAnimation | null`.
#[test]
fn name_check_rejects_an_undeclared_type() {
    let declarations = "--- Pass null to clear.\n\
        export type Clip = { null: \"null\", loop: boolean? }\n\
        export type Box<T> = { get: (self: Box<T>) -> T }\n\
        declare clips: (<K>(kind: K) -> Box<K>)\n\
        declare function play(clip: Clip | null, from: T): typeof(clips)\n";
    assert_eq!(
        undeclared_types(declarations),
        BTreeSet::from(["null".to_string(), "T".to_string()])
    );
}
