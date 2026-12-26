// Validity of the generated Luau declarations, checked with the embedded Luau parser.
// See: context/lib/scripting.md §7

use std::collections::{BTreeMap, BTreeSet};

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

fn is_name(token: &str) -> bool {
    token.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

/// One token list per declaration in an `as_module` rewrite.
fn statements(module: &str) -> Vec<Vec<&str>> {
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
    statements
}

/// The name a `type` or `export type` statement declares.
fn declared_type<'a>(statement: &[&'a str]) -> Option<&'a str> {
    let keyword = statement
        .iter()
        .take(2)
        .position(|token| *token == "type")?;
    Some(statement[keyword + 1])
}

/// Type names used but never declared. The parser accepts any identifier as a
/// type, so `T | null` parses; only resolving names rejects it.
fn undeclared_types(declarations: &str) -> BTreeSet<String> {
    let module = as_module(declarations);
    let statements = statements(&module);
    let declared: BTreeSet<&str> = statements
        .iter()
        .filter_map(|statement| declared_type(statement))
        .collect();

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

/// The `<...>` tokens right after `name`, brackets excluded; empty when none.
fn type_arguments<'a, 'b>(after_name: &'b [&'a str]) -> &'b [&'a str] {
    if after_name.first() != Some(&"<") {
        return &[];
    }
    let mut depth = 0;
    let close = after_name.iter().position(|token| {
        match *token {
            "<" => depth += 1,
            ">" => depth -= 1,
            _ => {}
        }
        depth == 0
    });
    &after_name[1..close.expect("unclosed type arguments")]
}

/// Generic aliases that reach themselves with arguments other than their own
/// parameters, directly or through other aliases. Luau rejects these, and an
/// editor then drops the whole declaration file.
fn bad_generic_recursion(declarations: &str) -> BTreeSet<String> {
    let module = as_module(declarations);
    let statements = statements(&module);
    let aliases: BTreeMap<&str, &[&str]> = statements
        .iter()
        .filter_map(|statement| {
            let name = declared_type(statement)?;
            let at = statement.iter().position(|token| *token == name)?;
            Some((name, &statement[at + 1..]))
        })
        .collect();
    let reachable = |from: &str| {
        let mut seen = BTreeSet::new();
        let mut pending = vec![from];
        while let Some(alias) = pending.pop() {
            for token in aliases[alias] {
                if let Some((name, _)) = aliases.get_key_value(token)
                    && seen.insert(*name)
                {
                    pending.push(name);
                }
            }
        }
        seen
    };

    let mut bad = BTreeSet::new();
    for (name, body) in &aliases {
        let parameters = type_arguments(body);
        if parameters.is_empty() {
            continue;
        }
        for user in reachable(name) {
            let recursive = user == *name || reachable(user).contains(name);
            let changes_arguments = aliases[user].iter().enumerate().any(|(index, token)| {
                token == name
                    && (user != *name || type_arguments(&aliases[user][index + 1..]) != parameters)
            });
            if recursive && changes_arguments {
                bad.insert(name.to_string());
            }
        }
    }
    bad
}

/// Most plain overloads one declaration may list. To resolve overloads, Luau's
/// new solver combines every subset of them, so the cost doubles with each one;
/// past eight it can give up, and an editor then drops the whole declaration
/// file. An overload with a type parameter of its own is never combined.
const MAX_PLAIN_OVERLOADS: usize = 8;

/// Declarations listing more than `MAX_PLAIN_OVERLOADS` overloads that have no
/// type parameter, as `(<Overload>(kind: "a") -> A) & ...` would.
fn costly_overloads(declarations: &str) -> BTreeSet<String> {
    let module = as_module(declarations);
    let mut costly = BTreeSet::new();
    for statement in statements(&module) {
        // One count per open bracket: joined overloads share a nesting level.
        // `&` precedes every overload but the first.
        let mut joined = vec![0];
        for (index, token) in statement.iter().enumerate() {
            match *token {
                "(" | "{" => joined.push(0),
                ")" | "}" => {
                    joined.pop();
                }
                "&" if statement[index + 1..].starts_with(&["(", "("]) => {
                    let count = joined.last_mut().expect("unbalanced brackets");
                    *count += 1;
                    if *count >= MAX_PLAIN_OVERLOADS {
                        costly.extend(declared_type(&statement).map(str::to_string));
                    }
                }
                _ => {}
            }
        }
    }
    costly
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

#[test]
fn generated_luau_has_no_bad_generic_recursion() {
    assert_eq!(
        bad_generic_recursion(&full_registry_luau()),
        BTreeSet::new()
    );
}

#[test]
fn generated_luau_has_no_costly_overloads() {
    assert_eq!(costly_overloads(&full_registry_luau()), BTreeSet::new());
}

/// Flat tagged variants spelled `Payload & { kind: "x" }`, by payload.
///
/// Luau's old solver does not carry an expected type into a table literal
/// through an intersection, so `kind = "x"` widens to `string` and correct
/// code is an error. A union of whole tables carries it.
fn intersected_variants(declarations: &str) -> BTreeSet<String> {
    declarations
        .split(" & { kind: \"")
        .filter_map(|before| before.rsplit_once('('))
        .map(|(_, payload)| payload.to_string())
        .filter(|payload| payload.chars().all(|c| c.is_ascii_alphanumeric()))
        .collect()
}

/// Types that intersect a table with a union of tables. The old solver rejects
/// correct literals for the same reason; write each arm out as a whole table.
fn intersected_unions(declarations: &str) -> BTreeSet<String> {
    declarations
        .lines()
        .filter(|line| line.contains(" } & ({ "))
        .map(|line| line.chars().take(60).collect())
        .collect()
}

#[test]
fn luau_literals_are_checked_against_whole_tables() {
    let luau = full_registry_luau();
    // `HeatGlow` is an alias, not a registered struct, and authors build it
    // with `glow.byHeat`, never as a literal.
    assert_eq!(
        intersected_variants(&luau),
        BTreeSet::from(["HeatGlow".to_string()])
    );
    assert_eq!(intersected_unions(&luau), BTreeSet::new());
}

/// `AttackDeclaration` writes out both `AttackParams` shapes, so a field added
/// to one must reach the other.
#[test]
fn attack_declaration_repeats_every_attack_params_shape() {
    let luau = full_registry_luau();
    let own = "beginningStance: Stance?, endingStance: Stance?, \
               release: AttackRelease?, recover: AttackRecover? }";
    let params = extract_decl_line(&luau, "export type AttackParams = ");
    let shapes: Vec<String> = params
        .trim_start_matches("export type AttackParams = ")
        .split(" | { weapon: ")
        .map(|shape| {
            shape
                .trim_start_matches("{ weapon: ")
                .trim_end_matches(" }")
        })
        .map(|shape| format!("{{ weapon: {shape}, {own}"))
        .collect();
    assert_eq!(shapes.len(), 2, "{params}");
    let expected = format!(
        "export type AttackDeclaration =\n  {}\n",
        shapes.join("\n  | ")
    );
    assert!(luau.contains(&expected), "expected:\n{expected}");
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

/// Regression: `PlayerComputedRef<T>` took a `PlayerOwner` whose handles reached
/// `DefenseLayer`, which holds a `PlayerComputedRef<number>`.
#[test]
fn recursion_check_rejects_a_cycle_that_changes_the_arguments() {
    let cycle = "export type Ref<T> = { value: T, by: (self: Ref<T>, owner: Owner) -> T }\n\
        export type Owner = { grant: (layer: Layer) -> () }\n\
        export type Layer = { current: Ref<number> }\n";
    assert_eq!(
        bad_generic_recursion(cycle),
        BTreeSet::from(["Ref".to_string()])
    );
    let broken = cycle.replace("(layer: Layer)", "(layer: string)");
    assert_eq!(bad_generic_recursion(&broken), BTreeSet::new());
}

/// Regression: `getMapEntities` listed 12 plain overloads and `defineReaction` 14.
#[test]
fn overload_check_rejects_more_plain_overloads_than_the_solver_takes() {
    let declare = |count: usize, generic: &str| {
        let overloads: Vec<String> = (0..count)
            .map(|index| format!("({generic}(kind: \"k{index}\") -> number)"))
            .collect();
        format!("declare pick: {}\n", overloads.join("\n  & "))
    };
    assert_eq!(costly_overloads(&declare(8, "")), BTreeSet::new());
    assert_eq!(
        costly_overloads(&declare(9, "")),
        BTreeSet::from(["__declared_pick".to_string()])
    );
    assert_eq!(costly_overloads(&declare(9, "<Overload>")), BTreeSet::new());
}

/// Regression: writing each arm out as a whole table dropped its fields' docs,
/// so hovering a narrowed `resource.magazine` showed only `number`.
#[test]
fn flat_variants_keep_their_payload_field_docs() {
    let mut registry = PrimitiveRegistry::new();
    registry
        .register_type("Ammo")
        .field("size", "u32", "Rounds held.")
        .field("arc?", "RepositionArc", "Spread.")
        .finish();
    registry
        .register_type("Bare")
        .field("size", "u32", "")
        .finish();
    registry
        .register_tagged_union("Resource")
        .flat()
        .variant("ammo", "Ammo", "Finite.")
        .variant("bare", "Bare", "")
        .finish();
    let luau = generate_luau(&registry);
    let expected = "export type Resource =\n  --- Finite.\n  {\n    kind: \"ammo\",\n    \
        --- Rounds held.\n    size: number,\n    --- Spread. Exactly two numbers.\n    \
        arc: {number}?,\n  }\n  | { kind: \"bare\", size: number }\n";
    assert!(luau.contains(expected), "{luau}");
}
