//! Names gate: `movement.slopes`, `movement.knockback` and
//! `movement.spacingRadius` each have one home, and the entries they replaced
//! appear in no content, SDK file or guide a modder reads. The readers reject
//! an old entry (`postretro-scripting-core`'s slopes tests), but only in a
//! script something loads.
//! See: context/lib/scripting.md §9 (One setting, one home)

use std::path::{Path, PathBuf};

use postretro_foundation::{KnockbackResponse, SharedMovementParams, SlopeParams};

use super::fluids_swim_surface_tests::dev_manifest;

/// Trees the gate walks, relative to the workspace root.
const ROOTS: &[&str] = &["content", "sdk", "docs"];

/// The block an entry left, the entry, and whether it may be written nowhere
/// at all.
const RETIRED: &[(&str, &str, bool)] = &[
    ("ground", "maxSlope", true),
    ("capsule", "spacingRadius", false),
    ("behavior", "spacingRadius", false),
    ("behavior", "knockback", false),
];

/// Files that name a retired entry: the changelog's upgrade notes, and the type
/// test that proves the editor flags one. Components joined by `/`.
const ALLOWED: &[&str] = &["docs/changelog.md", "sdk/type-tests/npc-movement.ts"];

const TEXT_EXTENSIONS: &[&str] = &["ts", "luau", "lua", "js", "md"];

/// `path` relative to `root`, its components joined by `/`.
pub(super) fn relative_slashed(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap()
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether `path` is a `.js` build output: a script with a `.ts` source beside
/// it. Those are gitignored and stale until the next build.
fn is_build_output(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "js") && path.with_extension("ts").is_file()
}

pub(super) fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if entry.file_name() != "node_modules" {
                collect(&path, out);
            }
        } else if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| TEXT_EXTENSIONS.contains(&ext))
            && !is_build_output(&path)
        {
            out.push(path);
        }
    }
}

/// Whether `rest`, the text after a name, assigns it.
pub(super) fn is_assigned(rest: &str) -> bool {
    rest.trim_start().starts_with([':', '='])
}

/// Whether `text` writes a `block` table whose own entries include `key`, in
/// TypeScript or Luau.
fn authors(text: &str, block: &str, key: &str) -> bool {
    text.match_indices(block).any(|(at, _)| {
        let rest = &text[at + block.len()..];
        let Some(open) = rest.find('{') else {
            return false;
        };
        if !matches!(rest[..open].trim(), ":" | "=") {
            return false;
        }
        let body = &rest[open + 1..];
        let mut depth = 1;
        for (index, c) in body.char_indices() {
            match c {
                '{' | '[' | '(' => depth += 1,
                '}' | ']' | ')' => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                return false;
            }
            if depth == 1
                && body[index..].starts_with(key)
                && is_assigned(&body[index + key.len()..])
            {
                return true;
            }
        }
        false
    })
}

#[test]
fn retired_movement_entries_appear_in_no_content_or_guide() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for tree in ROOTS {
        collect(&root.join(tree), &mut files);
    }
    assert!(
        files.len() > 100,
        "the gate walked only {} files; the trees moved or the walk broke",
        files.len()
    );

    let mut offenders = Vec::new();
    for path in &files {
        let relative = relative_slashed(&root, path);
        if ALLOWED.contains(&relative.as_str()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        for &(block, key, everywhere) in RETIRED {
            let dotted = format!("{block}.{key}");
            if authors(&text, block, key)
                || text.contains(&dotted)
                || (everywhere && text.contains(key))
            {
                offenders.push(format!("{relative}: `{dotted}`"));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "author `movement.slopes`, `movement.spacingRadius` and `movement.knockback`; \
         retired entries remain in:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_gate_sees_an_entry_in_either_language_and_only_in_its_own_block() {
    for text in [
        "behavior: {\n  initial: \"idle\",\n  activities: { idle: {} },\n  knockback: { scale: 1 },\n}",
        "behavior = { activities = { idle = {} }, knockback = { scale = 1 } }",
    ] {
        assert!(authors(text, "behavior", "knockback"), "{text}");
    }
    for text in [
        "movement: { knockback: { scale: 1 } }, behavior: { initial: \"idle\" }",
        "behavior: { initial: \"idle\" }, movement: { knockback: { scale: 1 } }",
        "behavior: { attacks: { claw: { knockback: { speed: 3 } } } }",
    ] {
        assert!(!authors(text, "behavior", "knockback"), "{text}");
    }
}

/// How far each dev character's head and chest reach did not change with the
/// entry's home.
#[test]
fn dev_characters_keep_their_movement_under_the_new_names() {
    let manifest = dev_manifest();
    let shared = |name: &str| -> SharedMovementParams {
        let entity = manifest
            .entities
            .iter()
            .find(|entity| entity.canonical_name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no `{name}` entity"));
        match (&entity.movement, &entity.npc_movement) {
            (Some(player), None) => player.shared.clone(),
            (None, Some(npc)) => npc.shared.clone(),
            _ => panic!("`{name}` has no `movement` block"),
        }
    };
    for (name, reach) in [
        ("player", 0.6),
        ("reference_enemy", 0.8),
        ("cannon_brute", 0.8),
        ("shadow_hunter", 0.65),
        ("limitator", 0.45),
        ("rifle_trooper", 0.55),
        ("rifle_warrior", 0.5),
        ("drone_companion", 0.55),
        ("faction_sentiment_cabal", 0.8),
        ("coop_target_dummy", 0.8),
    ] {
        assert_eq!(
            shared(name),
            SharedMovementParams {
                slopes: SlopeParams::default(),
                knockback: KnockbackResponse::default(),
                spacing_radius: Some(reach),
            },
            "`{name}`"
        );
    }
}
