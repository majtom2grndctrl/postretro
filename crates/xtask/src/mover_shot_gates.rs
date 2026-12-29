// Repository grep gates for movers blocking shots and sight: every shot,
// splash and sight site calls a combined (static plus mover) query, static
// line of sight stays in host hit validation, no consumer branches on a hit's
// source, client shots read the predicted mover table, and the human docs no
// longer say movers pass shots, splash or sight. Every one of those calls also
// names the surfaces that stop it: the shot rule everywhere, but for the
// named perception functions that ask for sight and the named ground probes that
// stand on every surface. Which query, and under which rule, is read over the
// whole of the three crates that fight. Run by preflight's `cargo test`, beside
// the other surface gates.
// See: context/lib/networking.md §Combat authority, §World-LOS-only validation ·
//      context/lib/entity_model.md §Components (Splash), §7c

use std::path::Path;

use crate::surface_gates::{line_of, relative, text_files, workspace_root};

/// The crates whose every cast is a shot, a splash or a sightline unless
/// [`GROUND_PROBES`] names it.
const CASTING_CRATES: &[&str] = &["crates/sim/src", "crates/ai/src", "crates/netcode/src"];

/// Production code that resolves a shot, a splash or an NPC sightline.
const SHOT_AND_SIGHT_SOURCES: &[&str] = &[
    "crates/sim/src/weapon",
    "crates/sim/src/sim/projectile_stage.rs",
    "crates/sim/src/sim/splash.rs",
    "crates/sim/src/sim/strike_stage.rs",
    "crates/sim/src/sim/mover_blast.rs",
    "crates/sim/src/sim/weapon_stage",
    "crates/sim/src/combat_positioning.rs",
    "crates/sim/src/combat_positioning",
    "crates/ai/src",
    "crates/netcode/src/splash_march.rs",
];

/// Each of these must call the combined query it names.
const COMBINED_CALLS: &[(&str, &str)] = &[
    ("crates/sim/src/weapon/mod.rs", "cast_ray_combined("),
    (
        "crates/sim/src/weapon/mod.rs",
        "cast_sphere_exact_combined(",
    ),
    (
        "crates/sim/src/sim/projectile_stage.rs",
        "cast_sphere_exact_combined(",
    ),
    ("crates/sim/src/sim/splash.rs", "line_of_sight_combined("),
    (
        "crates/sim/src/weapon/melee/sweep.rs",
        "line_of_sight_combined(",
    ),
    (
        "crates/sim/src/sim/mover_blast.rs",
        "mover_enclosing_point(",
    ),
    (
        "crates/netcode/src/splash_march.rs",
        "mover_enclosing_point(",
    ),
    ("crates/ai/src/perception.rs", "line_of_sight_combined("),
    (
        "crates/sim/src/combat_positioning.rs",
        "line_of_sight_combined(",
    ),
    (
        "crates/netcode/src/splash_march.rs",
        "cast_sphere_exact_combined(",
    ),
];

/// Static-only queries. None may appear in a shot or sight site: a ground probe
/// may cast a ray, and [`VALIDATION_SOURCES`] may read a line of sight.
const STATIC_QUERIES: &[&str] = &["line_of_sight(", "cast_sphere_exact(", "cast_ray("];

/// The only functions that cast at every surface, see-through ones included, as
/// (file, enclosing function): each looks down for something to stand on.
const GROUND_PROBES: &[(&str, &str)] = &[
    // A foot plants on a grate or a glass floor.
    ("crates/sim/src/sim/pose_inputs.rs", "probe_foot"),
    // A dropped item lands on one.
    (
        "crates/sim/src/sim/drop_placement.rs",
        "resolve_drop_position",
    ),
];

/// The only shot and sight functions that may build a world with no movers,
/// as (file, enclosing function). None fires against a level's movers.
const STATIC_ONLY_WORLDS: &[(&str, &str)] = &[
    // Test-support wrapper; the level path passes the tick's combined world.
    (
        "crates/sim/src/sim/weapon_stage/commands/local.rs",
        "run_local_weapon_command",
    ),
    // Equip never fires.
    (
        "crates/sim/src/sim/weapon_stage/commands/local.rs",
        "run_client_weapon_equip",
    ),
    // `#[cfg(test)]` fire helper, outside the cut test module.
    ("crates/sim/src/weapon/mod.rs", "tick_resolved"),
];

/// The only production homes of static line of sight outside physics: host
/// hit validation (`networking.md` §World-LOS-only validation), of a declared
/// shot and of a declared strike.
const VALIDATION_SOURCES: &[&str] = &[
    "crates/netcode/src/lib.rs",
    "crates/netcode/src/melee_hits.rs",
];

/// Queries whose last argument names the surfaces that stop them.
const RULED_QUERIES: &[&str] = &[
    "cast_ray_combined(",
    "cast_sphere_exact_combined(",
    "line_of_sight_combined(",
    "line_of_sight(",
];
const SHOT_RULE: &str = "StopRule::Shots";
const SIGHT_RULE: &str = "StopRule::Sight";
const EVERY_RULE: &str = "StopRule::EveryClass";

/// The only functions that may ask what sight passes, as (file, enclosing
/// function). Every other ruled call but a ground probe's, host hit validation
/// included, asks what shots pass.
const SIGHT_QUERIES: &[(&str, &str)] = &[
    ("crates/ai/src/perception.rs", "eye_sees_aim"),
    ("crates/sim/src/combat_positioning.rs", "slot_sees_target"),
];
/// The shot line perception and slot scoring ask for beside sight, as (file,
/// enclosing function): without it an NPC fires at glass it sees through.
const SHOT_LINE_QUERIES: &[(&str, &str)] = &[
    ("crates/ai/src/perception.rs", "eye_line_passes_shots"),
    (
        "crates/sim/src/combat_positioning.rs",
        "slot_shot_line_is_clear",
    ),
];

/// Reads of a hit's source that no shot, splash or sight consumer may branch on.
const SOURCE_READS: &[&str] = &[".source()", ".is_mover()", "CollisionSource"];

/// Client shot paths and the call each makes with its mover world.
const CLIENT_SHOT_CALLS: &[(&str, &str)] = &[
    (
        "crates/postretro/src/client_weapon/mod.rs",
        "weapon::resolve_client_shot(",
    ),
    ("crates/postretro/src/main.rs", "sim::advance_predicted("),
];

/// Human-facing files the Docs decision lists, and phrases that said movers
/// pass shots, splash or sight.
const DOC_FILES: &[&str] = &[
    "docs/scripting-reference.md",
    "docs/level_design.md",
    "sdk/lib/brain.ts",
    "sdk/lib/brain.luau",
    "sdk/types/postretro.d.ts",
    "sdk/types/postretro.d.luau",
    "crates/scripting-core/src/typedef/templates/sdk_lib.d.ts",
    "crates/scripting-core/src/typedef/templates/sdk_lib.luau",
    "crates/sim/src/scripting/primitives/mod.rs",
    "content/dev/maps/mover-setpiece.README.md",
];
const RETIRED_DOC_PHRASES: &[&str] = &[
    "do not yet block",
    "does not yet stop its line of sight",
    "static-world sightline",
    "static-world LOS",
    "static-world occlusion",
    "static-world collision ray",
    "movers and\nother entities do not",
    "movers and other entities do not",
];

/// A file's production text: test-only files are skipped, and a trailing
/// inline `#[cfg(test)]` test module is cut.
pub(crate) fn production_text(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let in_tests_dir = path.components().any(|part| part.as_os_str() == "tests");
    if name.contains("test") || in_tests_dir || path.extension()? != "rs" {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    Some(before_inline_tests(&text).to_string())
}

/// `text` up to its inline test module. A `mod tests;` line cuts nothing: its
/// tests are in another file, and production code may follow it.
fn before_inline_tests(text: &str) -> &str {
    let cut = [
        "#[cfg(test)]\nmod tests {",
        "#[cfg(test)]\npub(crate) mod tests {",
    ]
    .iter()
    .filter_map(|marker| text.find(marker))
    .min()
    .unwrap_or(text.len());
    &text[..cut]
}

pub(crate) fn sources(root: &Path, entries: &[&str]) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    for entry in entries {
        let path = root.join(entry);
        if path.is_dir() {
            files.extend(text_files(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files.dedup();
    files
}

/// Byte offsets of `needle` not preceded by an identifier character, so
/// `line_of_sight(` does not match `line_of_sight_combined(`'s prefix and
/// `cast_ray(` does not match `cast_ray_against_segment(`.
fn calls(text: &str, needle: &str) -> Vec<usize> {
    text.match_indices(needle)
        .filter(|(at, _)| {
            !text[..*at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
        .map(|(at, _)| at)
        .collect()
}

/// The name of the last `fn` item that starts before `at`: the function a
/// call at `at` sits in, for files without nested `fn` items.
fn enclosing_fn(text: &str, at: usize) -> Option<&str> {
    let before = &text[..at];
    let mut end = before.len();
    while let Some(found) = before[..end].rfind("fn ") {
        let at_boundary = before[..found]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        if at_boundary {
            let name = &before[found + "fn ".len()..];
            let len = name
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(name.len());
            return Some(&name[..len]);
        }
        end = found;
    }
    None
}

/// The argument text of the call starting at `open` (the byte after its `(`).
fn call_arguments(text: &str, open: usize) -> &str {
    let mut depth = 1;
    for (offset, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return &text[open..open + offset];
                }
            }
            _ => {}
        }
    }
    &text[open..]
}

/// Every call in `text` to one of `queries`, as (offset, query, enclosing
/// function).
fn query_sites<'t>(
    text: &'t str,
    queries: &'static [&'static str],
) -> Vec<(usize, &'static str, &'t str)> {
    queries
        .iter()
        .flat_map(|query| {
            calls(text, query)
                .into_iter()
                .map(move |at| (at, *query, enclosing_fn(text, at).unwrap_or("")))
        })
        .collect()
}

/// The static queries in `file` that neither host hit validation nor a ground
/// probe makes.
fn stray_static_queries(file: &str, text: &str) -> Vec<String> {
    query_sites(text, STATIC_QUERIES)
        .into_iter()
        .filter(|&(_, query, function)| {
            let allowed = match query {
                "line_of_sight(" => VALIDATION_SOURCES.contains(&file),
                "cast_ray(" => GROUND_PROBES.contains(&(file, function)),
                _ => false,
            };
            !allowed
        })
        .map(|(at, query, function)| format!("{file}:{}: {query} in {function}", line_of(text, at)))
        .collect()
}

/// The ruled queries in `file` that name another rule than their function's.
fn wrongly_ruled_queries(file: &str, text: &str) -> Vec<String> {
    query_sites(text, RULED_QUERIES)
        .into_iter()
        .filter_map(|(at, query, function)| {
            let expected = if SIGHT_QUERIES.contains(&(file, function)) {
                SIGHT_RULE
            } else if GROUND_PROBES.contains(&(file, function)) {
                EVERY_RULE
            } else {
                SHOT_RULE
            };
            let arguments = call_arguments(text, at + query.len());
            let rule = arguments.trim_end().trim_end_matches(',').trim_end();
            (!rule.ends_with(expected)).then(|| {
                format!(
                    "{file}:{}: {query} in {function} without {expected}",
                    line_of(text, at)
                )
            })
        })
        .collect()
}

#[test]
fn shot_splash_and_sight_sites_call_combined_queries_only() {
    let root = workspace_root();
    let mut hits = Vec::new();
    let mut casts = Vec::new();
    for path in sources(&root, CASTING_CRATES) {
        let Some(text) = production_text(&path) else {
            continue;
        };
        let file = relative(&root, &path);
        hits.extend(stray_static_queries(&file, &text));
        casts.extend(
            query_sites(&text, &["cast_ray("])
                .into_iter()
                .map(|(_, _, function)| (file.clone(), function.to_string())),
        );
    }
    assert!(
        hits.is_empty(),
        "static shot or sight queries remain:\n{}",
        hits.join("\n")
    );
    for (file, function) in GROUND_PROBES {
        assert!(
            casts
                .iter()
                .any(|(site, name)| site == file && name == function),
            "{file}: {function} no longer casts a static ray"
        );
    }

    for (file, call) in COMBINED_CALLS {
        let text = production_text(&root.join(file)).expect("a production source");
        assert!(
            !calls(&text, call).is_empty(),
            "{file} no longer calls {call}"
        );
    }
}

#[test]
fn static_only_worlds_stay_in_sites_that_never_fire() {
    let root = workspace_root();
    let mut stray = Vec::new();
    for path in sources(&root, SHOT_AND_SIGHT_SOURCES) {
        let Some(text) = production_text(&path) else {
            continue;
        };
        let file = relative(&root, &path);
        for at in calls(&text, "static_only(") {
            let function = enclosing_fn(&text, at).unwrap_or("");
            let allowed = STATIC_ONLY_WORLDS
                .iter()
                .any(|(site, name)| *site == file && *name == function);
            if !allowed {
                stray.push(format!(
                    "{file}:{}: static_only( in {function}",
                    line_of(&text, at)
                ));
            }
        }
    }
    assert!(
        stray.is_empty(),
        "shot or sight sites build a world without movers:\n{}",
        stray.join("\n")
    );
}

#[test]
fn static_line_of_sight_remains_only_in_host_hit_validation() {
    let root = workspace_root();
    let mut sites = Vec::new();
    for crate_dir in [
        "crates/sim/src",
        "crates/ai/src",
        "crates/netcode/src",
        "crates/postretro/src",
    ] {
        for path in text_files(&root.join(crate_dir)) {
            let Some(text) = production_text(&path) else {
                continue;
            };
            for at in calls(&text, "line_of_sight(") {
                sites.push((relative(&root, &path), line_of(&text, at)));
            }
        }
    }
    for source in VALIDATION_SOURCES {
        assert!(
            sites.iter().any(|(file, _)| file == source),
            "{source} no longer reads static line of sight"
        );
    }
    let stray: Vec<_> = sites
        .iter()
        .filter(|(file, _)| !VALIDATION_SOURCES.contains(&file.as_str()))
        .collect();
    assert!(
        stray.is_empty(),
        "static line of sight outside validation: {stray:?}"
    );
}

#[test]
fn every_ruled_query_names_the_shot_rule_but_the_named_sight_queries_and_ground_probes() {
    let root = workspace_root();
    let mut wrong = Vec::new();
    let mut ruled_sites = Vec::new();
    for path in sources(&root, CASTING_CRATES) {
        let Some(text) = production_text(&path) else {
            continue;
        };
        let file = relative(&root, &path);
        wrong.extend(wrongly_ruled_queries(&file, &text));
        ruled_sites.extend(
            query_sites(&text, RULED_QUERIES)
                .into_iter()
                .map(|(_, _, function)| (file.clone(), function.to_string())),
        );
    }
    assert!(
        wrong.is_empty(),
        "shot or sight queries name another rule:\n{}",
        wrong.join("\n")
    );
    for (file, function) in SIGHT_QUERIES.iter().chain(SHOT_LINE_QUERIES) {
        assert!(
            ruled_sites
                .iter()
                .any(|(site, name)| site == file && name == function),
            "{file}: {function} no longer casts under a rule"
        );
    }
    for source in VALIDATION_SOURCES {
        assert!(
            ruled_sites.iter().any(|(site, _)| site == source),
            "{source} no longer casts under a rule"
        );
    }
}

#[test]
fn no_shot_or_sight_consumer_branches_on_a_hits_source_and_the_read_is_public() {
    let root = workspace_root();
    let mut reads = Vec::new();
    for path in sources(&root, SHOT_AND_SIGHT_SOURCES) {
        let Some(text) = production_text(&path) else {
            continue;
        };
        for read in SOURCE_READS {
            for (at, _) in text.match_indices(read) {
                reads.push(format!("{}:{}", relative(&root, &path), line_of(&text, at)));
            }
        }
    }
    assert!(
        reads.is_empty(),
        "consumers branch on a hit's source:\n{}",
        reads.join("\n")
    );

    let moving = std::fs::read_to_string(root.join("crates/physics/src/collision/moving.rs"))
        .expect("physics combined queries");
    for public in [
        "pub fn source(&self) -> CollisionSource",
        "pub fn is_mover(&self) -> bool",
        "pub enum CollisionSource",
    ] {
        assert!(
            moving.contains(public),
            "the hit-source read is public: {public}"
        );
    }
}

#[test]
fn client_shot_paths_read_the_predicted_mover_table_never_a_presented_pose() {
    let root = workspace_root();
    for (file, call) in CLIENT_SHOT_CALLS {
        let text = production_text(&root.join(file)).expect("a production source");
        let at = calls(&text, call);
        assert!(!at.is_empty(), "{file} no longer calls {call}");
        for start in at {
            // The aim may be the presented one; the movers the shot casts
            // against may not.
            let mut arguments = call_arguments(&text, start + call.len());
            // It may be built once above the call, for the pull's bursts too.
            if arguments.contains("&collision_world") {
                let built = text[..start]
                    .rfind("let collision_world =")
                    .unwrap_or(start);
                arguments = &text[built..start];
            }
            let world_at = arguments
                .find("CombinedCollisionWorld::new(")
                .unwrap_or_else(|| {
                    panic!(
                        "{file}:{}: {call} casts against a combined world",
                        line_of(&text, start)
                    )
                });
            let world = call_arguments(arguments, world_at + "CombinedCollisionWorld::new(".len());
            assert!(
                world.contains("&self.kinematic_mover_tick_states"),
                "{file}:{}: {call} builds its movers from the prediction table",
                line_of(&text, start)
            );
            assert!(
                !world.contains("present"),
                "{file}:{}: {call} must not pose movers from a presentation",
                line_of(&text, start)
            );
        }
    }
}

#[test]
fn listed_docs_no_longer_say_movers_pass_shots_splash_or_sight() {
    let root = workspace_root();
    let mut found = Vec::new();
    for file in DOC_FILES {
        let text = std::fs::read_to_string(root.join(file)).expect("a listed doc");
        for phrase in RETIRED_DOC_PHRASES {
            for (at, _) in text.match_indices(phrase) {
                found.push(format!("{file}:{}: {phrase:?}", line_of(&text, at)));
            }
        }
    }
    assert!(
        found.is_empty(),
        "docs still say movers pass shots, splash or sight:\n{}",
        found.join("\n")
    );
}

#[test]
fn gate_helpers_match_whole_calls_and_their_arguments() {
    assert_eq!(
        calls("line_of_sight_combined(a)", "line_of_sight("),
        Vec::<usize>::new()
    );
    assert_eq!(calls("x(line_of_sight(a))", "line_of_sight("), vec![2]);
    assert_eq!(
        calls("cast_ray_against_segment(", "cast_ray("),
        Vec::<usize>::new()
    );
    assert_eq!(call_arguments("f(a, g(b), c) d", 2), "a, g(b), c");
    let text = "fn outer() {}\npub(crate) fn inner_fn(x: impl FnMut()) { g(); }";
    assert_eq!(
        enclosing_fn(text, text.find("g()").unwrap()),
        Some("inner_fn")
    );
    assert_eq!(enclosing_fn("let defn = 1; g()", 14), None);

    let elsewhere = "#[cfg(test)]\nmod tests;\nfn shoot() {}";
    assert_eq!(before_inline_tests(elsewhere), elsewhere);
    for module in ["mod tests {", "pub(crate) mod tests {"] {
        let inline = format!("fn shoot() {{}}\n#[cfg(test)]\n{module}\n}}");
        assert_eq!(before_inline_tests(&inline), "fn shoot() {}\n");
    }
}

#[test]
fn a_cast_outside_the_named_functions_is_caught_wherever_it_is_written() {
    const ANYWHERE: &str = "crates/sim/src/agent_steering.rs";
    let stray = |file: &str, function: &str, query: &str| {
        stray_static_queries(file, &format!("fn {function}() {{ {query}w, o); }}")).len()
    };
    for file in [VALIDATION_SOURCES[0], VALIDATION_SOURCES[1], ANYWHERE] {
        assert_eq!(stray(file, "f", "cast_ray("), 1, "{file}");
        assert_eq!(stray(file, "f", "cast_sphere_exact("), 1, "{file}");
    }
    for file in VALIDATION_SOURCES {
        assert_eq!(stray(file, "f", "line_of_sight("), 0, "{file}");
    }
    assert_eq!(stray(ANYWHERE, "f", "line_of_sight("), 1);

    let wrong = |file: &str, function: &str, rule: &str| {
        let text = format!("fn {function}() {{ cast_ray_combined(\n    o,\n    {rule},\n); }}");
        wrongly_ruled_queries(file, &text).len()
    };
    assert_eq!(wrong(ANYWHERE, "f", SHOT_RULE), 0);
    assert_eq!(wrong(ANYWHERE, "f", SIGHT_RULE), 1);
    assert_eq!(wrong(ANYWHERE, "f", EVERY_RULE), 1);

    for &(file, probe) in GROUND_PROBES {
        assert_eq!(stray(file, probe, "cast_ray("), 0, "{probe}");
        assert_eq!(stray(file, "f", "cast_ray("), 1, "beside {probe}");
        assert_eq!(wrong(file, probe, EVERY_RULE), 0, "{probe}");
        assert_eq!(wrong(file, probe, SHOT_RULE), 1, "{probe}");
        assert_eq!(wrong(file, "f", EVERY_RULE), 1, "beside {probe}");
    }
}
