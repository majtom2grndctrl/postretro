//! Source-scan gate: a weapon's mode-overridable stats are read through the
//! stat seam (`WeaponComponent::effective_in`, `action_descriptor`,
//! `action_program`) or a started execution's capture, never off the base
//! fields. A deliberate raw read carries a `stat-seam:` comment naming why; the
//! comment covers its paragraph, the lines down to the next blank one.

use std::path::{Path, PathBuf};

/// Fields an attack mode can replace or scale.
const MODE_FIELDS: [&str; 9] = [
    "primary",
    "secondary",
    "resolution",
    "projectile",
    "damage_type",
    "range",
    "splash",
    "knockback",
    "pellet_count",
];

/// Names a weapon component or descriptor is bound to in engine code.
const WEAPON_BINDINGS: [&str; 5] = ["weapon_component", "weapon", "component", "wielded", "held"];

/// Host tuning compares and rebuilds the base fields field by field; it carries
/// the mode table beside them instead of resolving a mode.
const HOST_TUNING: [&str; 2] = [
    "sim/src/scripting/builtins/net_descriptor.rs",
    "netcode/src/lib.rs",
];

/// Crates whose runtime reads weapon stats. The seam itself lives in
/// `entities`; `scripting-core` only lowers and validates descriptors.
const SCANNED_CRATES: [&str; 5] = ["sim", "ai", "postretro", "netcode", "combat-model"];

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn is_test_source(relative: &str) -> bool {
    relative.contains("test") || relative.contains("/fixtures")
}

/// The source above its first test module, which by convention closes a file.
fn runtime_part(source: &str) -> &str {
    [
        "#[cfg(test)]\nmod ",
        "#[cfg(test)]\npub(crate) mod ",
        "#[cfg(test)]\npub mod ",
    ]
    .iter()
    .filter_map(|marker| source.find(marker))
    .min()
    .map_or(source, |at| &source[..at])
}

/// Whether `code` (a line with its comment removed) reads a mode field off a
/// weapon binding. An assignment target is a write, not a read.
fn reads_mode_field(code: &str) -> bool {
    let bytes = code.as_bytes();
    WEAPON_BINDINGS.iter().any(|binding| {
        code.match_indices(binding).any(|(at, _)| {
            let before = at.checked_sub(1).map(|i| bytes[i]);
            if before.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return false;
            }
            let rest = code[at + binding.len()..].trim_start();
            let Some(rest) = rest.strip_prefix('.') else {
                return false;
            };
            let rest = rest.trim_start();
            MODE_FIELDS.iter().any(|field| {
                rest.strip_prefix(field).is_some_and(|after| {
                    !after
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_')
                        && !is_assignment(after)
                })
            })
        })
    })
}

fn is_assignment(after_field: &str) -> bool {
    let after = after_field.trim_start();
    after.starts_with('=') && !after.starts_with("==")
}

/// Raw reads in `source` not covered by a `stat-seam:` paragraph marker.
fn unmarked_reads(source: &str) -> Vec<(usize, String)> {
    let mut covered = false;
    let mut found = Vec::new();
    for (index, line) in runtime_part(source).lines().enumerate() {
        if line.trim().is_empty() {
            covered = false;
            continue;
        }
        let (code, comment) = line.split_once("//").unwrap_or((line, ""));
        if comment.contains("stat-seam:") {
            covered = true;
        }
        if !covered && reads_mode_field(code) {
            found.push((index + 1, line.trim().to_string()));
        }
    }
    found
}

#[test]
fn no_raw_weapon_reader_outside_the_stat_seam() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut offenders = Vec::new();
    for name in SCANNED_CRATES {
        let mut files = Vec::new();
        rust_sources(&crates.join(name).join("src"), &mut files);
        for path in files {
            let relative = path
                .strip_prefix(&crates)
                .expect("scanned under the crates directory")
                .to_string_lossy()
                .replace('\\', "/");
            if is_test_source(&relative) || HOST_TUNING.contains(&relative.as_str()) {
                continue;
            }
            let source = std::fs::read_to_string(&path).expect("readable source");
            for (line, text) in unmarked_reads(&source) {
                offenders.push(format!("{relative}:{line}: {text}"));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "read these through `effective_in`/`action_descriptor` or the capture, or mark \
         the paragraph `// stat-seam: <why>`:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_gate_sees_reads_and_ignores_writes_markers_and_other_fields() {
    assert!(reads_mode_field("let r = weapon.resolution;"));
    assert!(reads_mode_field("component . primary.charge"));
    assert!(reads_mode_field("if weapon.range == 2.0 {"));
    assert!(!reads_mode_field("component.range = 4.0;"));
    assert!(!reads_mode_field("weapon.ranged_thing"));
    assert!(!reads_mode_field("my_weapon.resolution"));
    assert!(!reads_mode_field("weapon.spread_degrees"));
    let marked = "// stat-seam: base lane\nlet a = weapon.primary;\nlet b = weapon.secondary;\n\nlet c = weapon.splash;";
    assert_eq!(
        unmarked_reads(marked),
        [(5, "let c = weapon.splash;".to_string())]
    );
}
