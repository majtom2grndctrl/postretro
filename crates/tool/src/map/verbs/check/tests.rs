//! Each `check` rule on a map that breaks it and on the nearest map that
//! does not, with the compiler's part stated by hand. `tests/map_check.rs`
//! asks the real one.
//!
//! See: context/lib/testing_guide.md

use std::ffi::OsStr;
use std::path::Path;

use glam::DVec3;
use postretro_level_format::fog_volumes::MAX_FOG_VOLUMES;

use super::finding::{Rule, Severity};
use super::{Checked, Unasked};
use crate::map::test_maps::{entity, map, plain, worldspawn};
use crate::map::verbs::edit::moves_tests::write_png;
use crate::map::verbs::input::load;
use crate::map::verbs::prl_build::{Outcome, Report, Run, Seed, SeedOutcome, Source};

/// A project file that lists an FGD of its own.
pub(super) const MANIFEST: &str = "[package]\nname = \"g\"\nmod = \"game\"\n\n[trenchbroom]\ngame = \"G\"\n\
                        definitions = [\"game.fgd\"]\n";

/// What the compiler says of a map: warnings, and an outcome.
pub(super) type Said = (Vec<&'static str>, fn() -> Outcome);

/// One entity, sealed: a compiler with nothing to report.
pub(super) fn sealed() -> Outcome {
    seeded(SeedOutcome::Sealed)
}

/// Nothing to test from.
pub(super) fn untested() -> Outcome {
    Outcome::Report(Report {
        probe_in_solid: false,
        seeds: vec![],
    })
}

/// View entity 0 with `outcome`, and a way out where it leaks.
pub(super) fn seeded(outcome: SeedOutcome) -> Outcome {
    let leaks = outcome == SeedOutcome::Leaks;
    Outcome::Report(Report {
        probe_in_solid: false,
        seeds: vec![Seed {
            source: Source::Entity(0),
            outcome,
            path: if leaks { vec![DVec3::ZERO] } else { Vec::new() },
            see_through: Vec::new(),
        }],
    })
}

/// A project on disk: `maps/map.map` beside the textures its brushes use.
pub(super) struct Bench {
    pub(super) root: tempfile::TempDir,
}

impl Bench {
    pub(super) fn new(text: &str) -> Self {
        let root = tempfile::tempdir().expect("a temp dir");
        for texture in ["kit/wall", "trim/cap", "kit/a", "kit/b", "kit/c"] {
            let file = root.path().join(format!("textures/{texture}.png"));
            write_png(&file, 64, 64);
        }
        std::fs::create_dir_all(root.path().join("maps")).expect("a folder");
        let bench = Self { root };
        bench.write("maps/map.map", text);
        bench
    }

    /// The brush fixtures name a bare `wall`, which no build finds: a map
    /// gets it from the folder the bench keeps it in.
    pub(super) fn write(&self, file: &str, text: &str) {
        let text = text.replace(") wall ", ") kit/wall ");
        std::fs::write(self.root.path().join(file), text).expect("writes");
    }

    pub(super) fn write_prefab(&self, name: &str, text: &str) {
        std::fs::create_dir_all(self.root.path().join("prefabs")).expect("a folder");
        self.write(&format!("prefabs/{name}.prefab.map"), text);
    }

    /// `check` on the map, the compiler answering as `said`.
    pub(super) fn check(&self, said: &Said) -> Checked {
        self.check_folder("maps", said)
    }

    pub(super) fn check_folder(&self, folder: &str, said: &Said) -> Checked {
        self.check_with(folder, &|| {
            Ok(Run {
                warnings: said.0.iter().map(|line| line.to_string()).collect(),
                outcome: said.1(),
            })
        })
    }

    fn check_with(&self, folder: &str, ask: &dyn Fn() -> Result<Run, Unasked>) -> Checked {
        let input = load(&self.root.path().join(folder), true).unwrap_or_else(|_| panic!("reads"));
        Checked::of(&input.maps, &|_, _| ask()).unwrap_or_else(|_| panic!("checks"))
    }
}

/// Each finding as rule, objects and message.
pub(super) fn found(text: &str, said: &Said) -> Vec<(Rule, Vec<String>, String)> {
    of(Bench::new(text).check(said))
}

pub(super) fn of(checked: Checked) -> Vec<(Rule, Vec<String>, String)> {
    let rows = checked.rows.into_iter();
    rows.map(|row| (row.rule, row.objects, row.message))
        .collect()
}

fn floor() -> String {
    plain([0.0, 0.0, -16.0], [512.0, 512.0, 0.0])
}

/// The floor and `entities`, which start at document entity 1, and a player.
pub(super) fn on_floor(entities: &[String]) -> String {
    world(&[], entities)
}

/// [`on_floor`] with more brushes in the world.
pub(super) fn world(brushes: &[String], entities: &[String]) -> String {
    let mut all = vec![worldspawn(&[&[floor()], brushes].concat())];
    all.extend_from_slice(entities);
    all.push(point("player_spawn", "480 480 32", &[]));
    map(&all)
}

/// A point entity of `class` with `keys`.
pub(super) fn point(class: &str, origin: &str, keys: &[(&str, &str)]) -> String {
    let mut all = vec![("classname", class), ("origin", origin)];
    all.extend_from_slice(keys);
    entity(1, &all, &[])
}

pub(super) fn light(origin: &str, keys: &[(&str, &str)]) -> String {
    let mut all = vec![("light", "200"), ("_falloff_range", "256")];
    all.extend_from_slice(keys);
    point("light", origin, &all)
}

pub(super) fn brushes(class: &str, keys: &[(&str, &str)], brush: String) -> String {
    let mut all = vec![("classname", class)];
    all.extend_from_slice(keys);
    entity(1, &all, &[brush])
}

pub(super) fn group(id: &str, name: &str, keys: &[(&str, &str)]) -> String {
    let mut all = vec![
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    all.extend_from_slice(keys);
    let x = id.parse::<f64>().unwrap_or(9.0) * 32.0;
    brushes("func_group", &all, plain([x, 0.0, 0.0], [x + 16.0; 3]))
}

fn lamps(count: usize) -> String {
    let lamps: Vec<String> = (0..count)
        .map(|at| point("fog_lamp", &format!("{} 32 32", 8 * at), &[]))
        .collect();
    on_floor(&lamps)
}

/// A map that breaks `rule` alone, what the compiler says of it, the objects
/// the finding names, and words of its message: the fault, and the mend.
fn broken(rule: Rule) -> (String, Said, Vec<String>, [&'static str; 2]) {
    let quiet: Said = (vec![], sealed);
    let lit = |keys: &[(&str, &str)]| on_floor(&[light("32 32 32", keys)]);
    let lamp = vec!["light@32,32,32".to_string()];
    match rule {
        Rule::Rejected => (
            lit(&[]),
            (vec![], || {
                Outcome::Rejected("entity 1 'light' has no reach".to_string())
            }),
            lamp,
            ["entity 1 'light' has no reach", "run check again"],
        ),
        Rule::Leak => (
            lit(&[]),
            (vec![], || seeded(SeedOutcome::Leaks)),
            lamp,
            ["the outside of the map reaches", "postretro map leaks"],
        ),
        Rule::NotSolid => {
            let open: String = plain([0.0; 3], [64.0; 3])
                .lines()
                .take(5)
                .map(|line| format!("{line}\n"))
                .collect();
            (
                world(&[open], &[]),
                quiet,
                vec!["brush[0,0,0..65,65,65]".to_string()],
                ["its planes do not close it", "`brush`"],
            )
        }
        Rule::Value => (
            on_floor(&[point(
                "light",
                "32 32 32",
                &[("light", "bright"), ("_falloff_range", "256")],
            )]),
            quiet,
            lamp,
            ["`light` is \"bright\"", "whole number"],
        ),
        Rule::NeededKey => (
            on_floor(&[point(
                "entity_spawner",
                "32 32 32",
                &[("archetype", "grunt")],
            )]),
            quiet,
            vec!["entity_spawner@32,32,32".to_string()],
            ["`count` is absent", "set it to how many"],
        ),
        Rule::MissingTexture => (
            world(
                &[plain([64.0; 3], [128.0; 3]).replace("wall", "trim/cop")],
                &[],
            ),
            quiet,
            vec!["brush[64,64,64..128,128,128]".to_string()],
            ["texture `trim/cop` has no PNG", "did you mean `trim/cap`"],
        ),
        Rule::FogCap => (
            lamps(MAX_FOG_VOLUMES + 1),
            quiet,
            vec![format!("fog_lamp@{},32,32", 8 * MAX_FOG_VOLUMES)],
            ["the engine takes the first", "remove or join some"],
        ),
        Rule::SharedId => (
            on_floor(&[group("3", "hall", &[]), group("3", "door", &[])]),
            quiet,
            vec!["group#3".to_string()],
            [
                "\"hall\", \"door\"",
                "merge <base> <ours> <theirs> -o <out>",
            ],
        ),
        Rule::UnknownClass => (
            on_floor(&[point("gremlin", "32 32 32", &[])]),
            quiet,
            vec!["gremlin@32,32,32".to_string()],
            ["`gremlin`", "[trenchbroom] definitions"],
        ),
        Rule::UnknownKey => (
            lit(&[("_falloff_rnge", "256")]),
            quiet,
            lamp,
            [
                "declares no key `_falloff_rnge`",
                "did you mean `_falloff_range`",
            ],
        ),
        Rule::DanglingReference => (
            on_floor(&[
                brushes(
                    "kinematic_mover",
                    &[("name", "door"), ("path", "door_opne")],
                    plain([0.0; 3], [32.0; 3]),
                ),
                point("kinematic_waypoint", "16 16 64", &[("name", "door_open")]),
            ]),
            quiet,
            vec!["name:door".to_string()],
            ["`path` names `door_opne`", "did you mean `door_open`"],
        ),
        Rule::Instance => (
            on_floor(&[group("3", "prefab:lamp@a00000000", &[])]),
            quiet,
            vec!["group#3".to_string()],
            ["no usable prefab", "Get it back from git"],
        ),
        Rule::UnusablePrefab => (
            lit(&[("_tb_protected_properties", "light")]),
            quiet,
            lamp,
            ["no `label`", "label=<name>"],
        ),
        Rule::BuriedLight => (
            on_floor(&[light("32 32 -8", &[])]),
            quiet,
            vec!["light@32,32,-8".to_string()],
            ["lies inside 'brush[0,0,-16..512,512,0]'", "`move` it"],
        ),
        Rule::ChangedCopy => (
            linked(&plain([256.0, 0.0, 0.0], [321.0, 64.0, 64.0])),
            quiet,
            vec!["group#2".to_string()],
            ["no longer matches", "`unlink` this one"],
        ),
        Rule::ScaledCopy => (
            scaled_first_or_last(false),
            quiet,
            vec!["group#2".to_string()],
            ["scaled or sheared", "`unlink` this one"],
        ),
        Rule::DroppedKey => (
            on_floor(&[group("3", "hall", &[("message", "hello")])]),
            quiet,
            vec!["group#3".to_string()],
            ["drops it on its next save", "on the entities inside"],
        ),
        Rule::DroppedContainer => (
            on_floor(&[group("3", "", &[])]),
            quiet,
            vec![],
            ["_tb_name", "in the map's text"],
        ),
        Rule::LeaksUntested => (
            map(&[worldspawn(&[floor()])]),
            (vec![], untested),
            vec![],
            ["nothing was tested for leaks", "add a `player_spawn`"],
        ),
        Rule::UnreadDefinitions => (
            on_floor(&[]),
            quiet,
            vec![],
            ["game.fgd", "cannot read this file"],
        ),
        Rule::CompilerWarning => (
            lit(&[]),
            (vec!["entity 1 'light' is odd"], sealed),
            lamp,
            ["entity 1 'light' is odd", ""],
        ),
    }
}

/// Link `room`: a cube and `copy`, which TrenchBroom placed 256 along x.
fn linked(copy: &str) -> String {
    let still = plain([0.0; 3], [64.0; 3]);
    on_floor(&[
        room("1", "1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1", &still),
        room("2", "1 0 0 256 0 1 0 0 0 0 1 0 0 0 0 1", copy),
    ])
}

fn room(id: &str, placement: &str, brush: &str) -> String {
    brushes(
        "func_group",
        &[
            ("_tb_type", "_tb_group"),
            ("_tb_name", "room"),
            ("_tb_id", id),
            ("_tb_linked_group_id", "room"),
            ("_tb_transformation", placement),
        ],
        brush.to_string(),
    )
}

/// Two copies, one drawn out to twice its width as TrenchBroom's scale
/// records it, and which of them comes first.
pub(super) fn scaled_first_or_last(first: bool) -> String {
    let still = |id| {
        room(
            id,
            "1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1",
            &plain([0.0; 3], [64.0; 3]),
        )
    };
    let wide = |id| {
        room(
            id,
            "2 0 0 256 0 1 0 0 0 0 1 0 0 0 0 1",
            &plain([256.0, 0.0, 0.0], [384.0, 64.0, 64.0]),
        )
    };
    if first {
        on_floor(&[wide("1"), still("2")])
    } else {
        on_floor(&[still("1"), wide("2")])
    }
}

#[test]
fn each_check_rule_reports_at_its_severity() {
    for &rule in Rule::ALL {
        let (text, said, objects, words) = broken(rule);
        let bench = Bench::new(&text);
        if rule == Rule::UnreadDefinitions {
            bench.write("postretro.toml", MANIFEST);
        }
        let checked = if rule == Rule::UnusablePrefab {
            bench.write_prefab("lamp", &text);
            bench.check_folder("prefabs", &said)
        } else {
            bench.check(&said)
        };
        let error = checked.code() == 1;
        let found = of(checked);
        let [(got, named, message)] = &found[..] else {
            panic!("{rule:?} alone, once: {found:#?}");
        };
        assert_eq!((*got, named), (rule, &objects), "{message}");
        for word in words {
            assert!(message.contains(word), "{rule:?}: {message}");
        }
        let expected = match rule {
            Rule::Rejected
            | Rule::Leak
            | Rule::NotSolid
            | Rule::Value
            | Rule::NeededKey
            | Rule::MissingTexture
            | Rule::FogCap
            | Rule::SharedId => Severity::Error,
            Rule::UnknownClass
            | Rule::UnknownKey
            | Rule::DanglingReference
            | Rule::BuriedLight
            | Rule::ChangedCopy
            | Rule::ScaledCopy
            | Rule::Instance
            | Rule::UnusablePrefab
            | Rule::DroppedKey
            | Rule::DroppedContainer
            | Rule::LeaksUntested
            | Rule::UnreadDefinitions
            | Rule::CompilerWarning => Severity::Warning,
        };
        assert_eq!(rule.severity(), expected, "{rule:?}");
        assert_eq!(error, expected == Severity::Error, "{rule:?}");
    }
}

#[test]
fn check_exits_by_its_worst_finding() {
    let clean = Bench::new(&on_floor(&[])).check(&(vec![], sealed));
    assert_eq!(clean.code(), 0);
    assert!(clean.rows.is_empty());
    let text = clean.to_text();
    assert!(text.contains("map.map: 0 errors, 0 warnings\n"), "{text}");
    assert!(
        text.ends_with(
            "Not tested: lighting, texture bake and script errors, which only a full build \
             finds.\n"
        ),
        "{text}"
    );

    let warned = on_floor(&[point("gremlin", "32 32 32", &[])]);
    assert_eq!(Bench::new(&warned).check(&(vec![], sealed)).code(), 0);

    // One error among a directory's maps.
    let bench = Bench::new(&warned);
    let trap = on_floor(&[point("projectile_trap", "32 32 32", &[])]);
    bench.write("maps/trap.map", &trap);
    let checked = bench.check(&(vec![], sealed));
    assert_eq!(checked.code(), 1);
    let files: Vec<&OsStr> = checked
        .rows
        .iter()
        .map(|row| Path::new(&row.file).file_name().expect("a name"))
        .collect();
    assert_eq!(files, ["map.map", "trap.map"]);

    // With no compiler to ask, the tool's findings stand and the run fails.
    let checked = bench.check_with("maps", &|| Err((None, "no prl-build".to_string())));
    assert_eq!((checked.code(), checked.rows.len()), (2, 2));
    let text = checked.to_text();
    assert!(
        text.contains("Not tested: what the compiler finds"),
        "{text}"
    );
    assert!(checked.to_json().contains("no prl-build"));
}

#[test]
fn one_fault_on_many_objects_is_one_finding_that_counts_them() {
    let lamps: Vec<String> = (0..6)
        .map(|at| light(&format!("{} 32 32", 32 * at), &[("hue", "9")]))
        .collect();
    let checked = Bench::new(&on_floor(&lamps)).check(&(vec![], sealed));
    let [row] = &checked.rows[..] else {
        panic!("{:?}", checked.rows.len());
    };
    assert_eq!((row.count, row.objects.len()), (6, 6));
    let text = checked.to_text();
    assert!(
        text.contains(
            "light@96,32,32 and 2 more (--json names all): `light` declares no key `hue`"
        ),
        "{text}"
    );
}

/// An edit never runs `check`, so an agent hears of a dead entity only where
/// its instructions end on it. The guide also holds each rule and severity.
#[test]
fn the_guide_and_template_end_on_check() {
    let read = |path: &str| {
        // Read at run time, not baked in by `env!`: this crate ships.
        let tool = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
        let root = std::path::Path::new(&tool).join("../..");
        std::fs::read_to_string(root.join(path)).expect("a doc")
    };
    let guide = read("docs/map-agent-guide.md");
    let template = read("sdk/templates/AGENTS.md");
    let last = template.trim_end().lines().last().expect("a last line");
    assert!(
        last.starts_with("Before you hand a map back, run `postretro map check`"),
        "{last}"
    );
    assert!(guide.contains("Run `check` last, before you hand a map back"));

    let (_, section) = guide
        .split_once("\n## Before you hand a map back\n")
        .expect("the section");
    let rows: Vec<(&str, &str)> = section
        .lines()
        .take_while(|line| !line.starts_with("## "))
        .filter_map(|line| line.strip_prefix("| `")?.split_once("` | "))
        .filter_map(|(rule, rest)| Some((rule, rest.split_once(" | ")?.0)))
        .collect();
    let rules: Vec<(&str, &str)> = Rule::ALL
        .iter()
        .map(|rule| (rule.id(), rule.severity().noun()))
        .collect();
    assert_eq!(rows, rules);
}

#[test]
fn help_lists_every_rule_under_its_severity() {
    let help = crate::map::execute(vec!["check".into(), "--help".into()]).stdout;
    let (errors, warnings) = help.split_once("\nWARNINGS").expect("two lists");
    for rule in Rule::ALL {
        let list = match rule.severity() {
            Severity::Error => errors,
            Severity::Warning => warnings,
        };
        let line = format!("\n  {} ", rule.id());
        assert!(list.contains(&line), "{}", rule.id());
    }
}
