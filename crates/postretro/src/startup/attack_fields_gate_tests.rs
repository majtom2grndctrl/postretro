//! Attack fields gate: `damage`, `maxRange` and `damageType` belong to an
//! enemy attack's strike, and no script or guide a modder reads writes one on
//! the attack. The readers refuse one (`postretro-scripting-core`'s
//! `strike_attack_load_tests`), but only in a script something loads.
//! See: context/lib/scripting.md §9 (One setting, one home)

use std::path::Path;

use super::movement_names_gate_tests::{collect, is_assigned, relative_slashed};

/// Trees the gate walks, relative to the workspace root.
const ROOTS: &[&str] = &["content/dev", "sdk", "docs"];
const FIELDS: [&str; 3] = ["damage", "maxRange", "damageType"];
/// Files that show the mistake on purpose: the upgrade notes' "before", and the
/// type test that proves the editor flags one. Components joined by `/`.
const ALLOWED: &[&str] = &["docs/changelog.md", "sdk/type-tests/e16-melee.ts"];

/// The field a `defineAttack` table in `text` writes among its own entries, in
/// TypeScript or Luau.
fn authored(text: &str) -> Option<&'static str> {
    text.match_indices("defineAttack(").find_map(|(at, call)| {
        let args = &text[at + call.len()..];
        let table = &args[args.find(['{', ')'])?..];
        own_entry(table.strip_prefix('{')?)
    })
}

fn own_entry(table: &str) -> Option<&'static str> {
    let mut depth = 1;
    let mut previous = ' ';
    for (index, c) in table.char_indices() {
        match c {
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return None;
        }
        let starts_a_word = !previous.is_alphanumeric();
        if depth == 1 && starts_a_word {
            let rest = &table[index..];
            let field = FIELDS.into_iter().find(|field| {
                rest.strip_prefix(field).is_some_and(|after| {
                    is_assigned(after) || after.trim_start().starts_with([',', '}'])
                })
            });
            if field.is_some() {
                return field;
            }
        }
        previous = c;
    }
    None
}

#[test]
fn no_attack_authors_its_strikes_damage_reach_or_damage_type() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for tree in ROOTS {
        collect(&root.join(tree), &mut files);
    }
    let mut attacks = 0;
    let mut offenders = Vec::new();
    for path in &files {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        attacks += text.matches("defineAttack(").count();
        let relative = relative_slashed(&root, path);
        if ALLOWED.contains(&relative.as_str()) {
            continue;
        }
        if let Some(field) = authored(&text) {
            offenders.push(format!("{relative}: `{field}`"));
        }
    }
    assert!(attacks > 40, "the walk met only {attacks} attacks");
    assert!(
        offenders.is_empty(),
        "put these on a strike from `defineStrike`:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_gate_sees_a_field_in_either_language_and_only_on_the_attack_itself() {
    for (text, field) in [
        ("defineAttack({ damage: 8, cooldownMs: 1 })", "damage"),
        (
            "defineAttack(\"jab\", { cooldownMs = 1, maxRange = 2 })",
            "maxRange",
        ),
        (
            "defineAttack({\n  strike: claw,\n  damageType: shock,\n})",
            "damageType",
        ),
        ("defineAttack({ damage, cooldownMs })", "damage"),
    ] {
        assert_eq!(authored(text), Some(field), "{text}");
    }
    for text in [
        "defineAttack({ strike: claw, cooldownMs: 1 }); defineStrike({ damage: 8 })",
        "defineAttack({ strike: defineStrike({ arc: 90, damage: 8 }), cooldownMs: 1 })",
        "defineAttack(\"jab\", { strike = claw, baseDamage = 3 })",
        "call defineAttack(name) with { damage: 8 }",
    ] {
        assert_eq!(authored(text), None, "{text}");
    }
}
