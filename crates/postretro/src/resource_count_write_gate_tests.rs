// Source gate: a carrier resource count (`ResourceEntry::count`) is private
// and changes only at its named engine call sites — granting, taking, spending,
// refilling, spawn/NPC seeding, carried restore, checkpoint rollback, and
// hot-reload remapping. A new writer must join this list on purpose.
// See: context/lib/items.md §1 · context/lib/scripting.md §5

use std::path::{Path, PathBuf};

/// Every `(file, enclosing fn)` that may mutate a carrier resource count. Each
/// entry must still match at least one write so the gate cannot pass silently.
const NAMED_CALL_SITES: &[(&str, &str)] = &[
    ("entities/src/components/ammo_reserve.rs", "credit_capped"),
    ("entities/src/components/ammo_reserve.rs", "spend"),
    (
        "entities/src/components/ammo_reserve.rs",
        "take_without_spend",
    ),
    (
        "entities/src/components/ammo_reserve.rs",
        "seed_loadout_reserve",
    ),
    (
        "entities/src/components/ammo_reserve.rs",
        "seed_from_vocabulary",
    ),
    (
        "entities/src/components/ammo_reserve.rs",
        "seed_npc_direct_resources",
    ),
    ("entities/src/components/ammo_reserve.rs", "restore_carried"),
    ("entities/src/components/ammo_reserve.rs", "settle"),
    ("entities/src/components/ammo_reserve.rs", "settle_ready"),
    ("entities/src/components/ammo_reserve.rs", "advance_refill"),
    (
        "entities/src/components/ammo_reserve.rs",
        "restore_checkpoint",
    ),
    ("entities/src/components/ammo_reserve.rs", "credit"),
    ("entities/src/components/ammo_reserve.rs", "set_exact"),
    ("entities/src/components/ammo_reserve.rs", "take"),
    (
        "entities/src/components/ammo_reserve.rs",
        "settle_resources_now",
    ),
    ("entities/src/components/grant.rs", "grant_resource"),
    ("entities/src/components/grant.rs", "take_resource"),
    ("entities/src/components/grant.rs", "spend_resource"),
    ("sim/src/weapon/execution.rs", "debit"),
    ("sim/src/weapon/checkpoint.rs", "restore"),
    ("sim/src/sim/settlement/journal.rs", "restore"),
    (
        "sim/src/sim/weapon_stage/state.rs",
        "transition_wieldable_state",
    ),
    (
        "sim/src/sim/resource_parameters.rs",
        "evaluate_resource_parameters",
    ),
    (
        "sim/src/sim/resource_parameters.rs",
        "tick_carrier_resources",
    ),
    (
        "sim/src/scripting/builtins/wieldable_inventory.rs",
        "seed_weapon_reserve",
    ),
    (
        "sim/src/scripting/builtins/wieldable_inventory.rs",
        "restore_carried_reserve",
    ),
    ("sim/src/scripting/save_files/loadout.rs", "to_carried"),
    ("ai/src/weapon_controller/lifecycle.rs", "sync"),
    (
        "scripting-core/src/resource_vocabulary.rs",
        "commit_resource_vocabulary",
    ),
];

fn crates_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn is_test_file(relative: &str) -> bool {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    relative.contains("/tests/")
        || relative.contains("_tests/")
        || name == "tests.rs"
        || name == "test_fixtures.rs"
        || name.ends_with("_tests.rs")
        || name.ends_with("_test.rs")
        || name.ends_with("_test_fixtures.rs")
}

/// Every non-test `.rs` file under `crates/*/src`, relative to `crates/`.
fn sources() -> Vec<(String, String)> {
    let root = crates_root();
    let mut out = Vec::new();
    let mut stack: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|entry| entry.path().join("src"))
        .filter(|path| path.is_dir())
        .collect();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let relative = path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                if !is_test_file(&relative) {
                    out.push((relative, std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
    }
    out
}

fn names_a_resource(source: &str) -> bool {
    ["AmmoReserve", "ResourceEntry", "ResourceVocabulary"]
        .iter()
        .any(|name| source.contains(name))
}

fn writes_resource_count(relative: &str, line: &str) -> bool {
    let code = line.split("//").next().unwrap_or("");
    let assigns_count = if relative.ends_with("entities/src/components/ammo_reserve.rs") {
        code.match_indices(".count").any(|(at, _)| {
            let rest = code[at + ".count".len()..].trim_start();
            ["=", "+=", "-=", "*=", "/="]
                .iter()
                .any(|op| rest.starts_with(op) && !rest.starts_with("=="))
        })
    } else {
        false
    };
    let calls_mutator = [
        ".credit_capped(",
        ".spend(",
        ".take_without_spend(",
        ".seed_loadout_reserve(",
        ".restore_carried(",
        ".settle(",
        ".settle_ready(",
        ".advance_refill(",
        ".remap_to_vocabulary(",
        ".remap_held_to_vocabulary(",
        ".restore_checkpoint(",
        ".seed_npc_direct_resources(",
        ".credit(",
        ".set_exact(",
    ]
    .iter()
    .any(|needle| code.contains(needle));
    // Exclude unrelated `Option::take()` and single-argument `Iterator::take(n)`:
    // `AmmoReserve::take(&mut self, name, n)` always takes a comma-separated pair.
    let calls_reserve_take = code.match_indices(".take(").any(|(at, _)| {
        let after = &code[at + ".take(".len()..];
        after
            .split(')')
            .next()
            .is_some_and(|args| args.contains(','))
    });
    assigns_count || calls_mutator || calls_reserve_take
}

fn enclosing_fn(lines: &[&str], line: usize) -> Option<String> {
    lines[..=line].iter().rev().find_map(|text| {
        let at = text.find("fn ")?;
        let before = &text[..at];
        if !before.trim().is_empty()
            && !before.trim_end().ends_with("pub")
            && !before.trim_end().ends_with(')')
            && !before.trim_end().ends_with("const")
        {
            return None;
        }
        let name: String = text[at + 3..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        (!name.is_empty()).then_some(name)
    })
}

#[test]
fn resource_count_field_is_private() {
    let path = crates_root().join("entities/src/components/ammo_reserve.rs");
    let source = std::fs::read_to_string(&path).unwrap();
    assert!(
        !source.contains("pub count:") && !source.contains("pub(crate) count:"),
        "`ResourceEntry::count` must stay private so all writes route through named chokepoints"
    );
}

#[test]
fn resource_count_writes_stay_behind_named_call_sites() {
    let mut found = Vec::new();
    let mut strays = Vec::new();
    for (relative, source) in sources() {
        if !names_a_resource(&source) {
            continue;
        }
        let lines: Vec<&str> = source.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            if index > 0
                && lines[index - 1].trim() == "#[cfg(test)]"
                && (trimmed.starts_with("mod ") || trimmed.contains(" mod "))
                && trimmed.ends_with('{')
            {
                break;
            }
            if !writes_resource_count(&relative, line) {
                continue;
            }
            let function = enclosing_fn(&lines, index).unwrap_or_default();
            let site = NAMED_CALL_SITES
                .iter()
                .find(|(file, name)| relative.ends_with(file) && function == *name);
            match site {
                Some(site) => found.push(*site),
                None => strays.push(format!(
                    "{relative}:{} in `{function}`: {}",
                    index + 1,
                    line.trim()
                )),
            }
        }
    }
    assert!(
        strays.is_empty(),
        "resource counts change only at the named call sites; add a new writer to \
         NAMED_CALL_SITES on purpose:\n{}",
        strays.join("\n")
    );
    for site in NAMED_CALL_SITES {
        assert!(
            found.contains(site),
            "named call site {site:?} no longer writes a resource count; update the gate"
        );
    }
}

#[test]
fn the_write_gate_flags_a_stray_writer() {
    assert!(writes_resource_count(
        "entities/src/components/ammo_reserve.rs",
        "    entry.count = 0;"
    ));
    assert!(writes_resource_count(
        "sim/src/foo.rs",
        "    reserve.set_exact(\"shells\", 10);"
    ));
    assert!(writes_resource_count(
        "sim/src/foo.rs",
        "    reserve.credit(\"shells\", 5);"
    ));
    assert!(writes_resource_count(
        "sim/src/foo.rs",
        "    reserve.take(\"shells\", 2);"
    ));
    assert!(!writes_resource_count(
        "sim/src/foo.rs",
        "    let x = option.take();"
    ));
    assert!(!writes_resource_count(
        "sim/src/foo.rs",
        "    let x = iter.take(5);"
    ));
    assert!(!writes_resource_count(
        "entities/src/components/ammo_reserve.rs",
        "    if entry.count == 0 {"
    ));
    assert!(!writes_resource_count(
        "sim/src/foo.rs",
        "    // reserve.set_exact(\"shells\", 10);"
    ));
}
