//! What the references of `references.map` reach in the level the built
//! `prl-build` makes, held against `references.tsv`, which the tool's own
//! lookup is tested on (`map::references`); and the maps of
//! `references-refused.tsv`, which the compiler refuses. A process test,
//! since it runs the compiler.
//!
//! See: context/lib/testing_guide.md

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use postretro_level_format::assemblies::{AssembliesSection, AssemblyTable};
use postretro_level_format::ghost_links::GhostLinksSection;
use postretro_level_format::kinematic_geometry::{KinematicGeometrySection, KinematicPathNode};
use postretro_level_format::map_entity::MapEntitySection;
use postretro_level_format::seams::SeamsSection;
use postretro_level_format::teleporters::{TeleportMode, TeleportersSection};
use postretro_level_format::trigger_volumes::{TargetScope, TriggerVolumesSection};
use postretro_level_format::{SectionId, read_container, read_section_data};

mod support;

/// Quake units to engine metres.
const SCALE: f64 = 0.0254;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/map")
        .join(name);
    std::fs::read_to_string(path).expect("the fixture")
}

/// A table's rows by reference: what `from`'s `key` reaches.
type Table = BTreeMap<(String, String), String>;

fn compile(map: &Path, args: &[&str]) -> Output {
    Command::new(support::prl_build())
        .arg(map)
        .arg("--no-tui")
        .args(args)
        .current_dir(map.parent().expect("a folder"))
        .output()
        .expect("prl-build runs")
}

/// The keys of each entity of a map in file order.
fn entities(map: &str) -> Vec<HashMap<&str, &str>> {
    let blocks = map.split("\n// entity ").skip(1);
    blocks
        .map(|block| {
            let keys = block.lines().filter(|line| line.starts_with('"'));
            keys.map(|line| {
                let mut quoted = line.split('"');
                let mut next = || quoted.nth(1).expect("a quoted word");
                (next(), next())
            })
            .collect()
        })
        .collect()
}

/// The height of a point, in the map's units. No two of `references.map`
/// that a reference can reach share one.
fn height(origin: [f32; 3]) -> i64 {
    (f64::from(origin[1]) / SCALE).round() as i64
}

#[test]
fn the_compiled_level_joins_what_the_tool_says_it_does() {
    let text = fixture("references.map");
    let folder = tempfile::tempdir().expect("a temp dir");
    let map = folder.path().join("references.map");
    std::fs::write(&map, &text).expect("the map writes");
    let output = compile(
        &map,
        &["--lightmap-density", "0.5", "--sh-probe-spacing", "4"],
    );
    assert!(
        output.status.success(),
        "the map compiles\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let entities = entities(&text);
    let label = |entity: u32| entities[entity as usize]["label"];
    let at_height: HashMap<i64, &str> = entities
        .iter()
        .filter_map(|keys| {
            let height = keys.get("origin")?.split(' ').nth(2)?.parse().ok()?;
            Some((height, *keys.get("label")?))
        })
        .collect();
    let placed = |origin: [f32; 3]| at_height[&height(origin)];

    let level = std::fs::read(map.with_extension("prl")).expect("the level reads");
    let mut cursor = std::io::Cursor::new(level.as_slice());
    let meta = read_container(&mut cursor).expect("a level");
    let mut section = |id: SectionId| {
        read_section_data(&mut cursor, &meta, id as u32)
            .expect("the section reads")
            .expect("the level holds the section")
    };
    let movers = KinematicGeometrySection::from_bytes(&section(SectionId::KinematicGeometry))
        .expect("movers")
        .movers;
    let teleporters = TeleportersSection::from_bytes(&section(SectionId::Teleporters))
        .expect("teleporters")
        .teleporters;
    let links = GhostLinksSection::from_bytes(&section(SectionId::GhostLinks))
        .expect("ghost links")
        .links;
    let seams = SeamsSection::from_bytes(&section(SectionId::Seams))
        .expect("seams")
        .seams;
    let triggers = TriggerVolumesSection::from_bytes(&section(SectionId::TriggerVolumes))
        .expect("triggers")
        .triggers;
    let placements = MapEntitySection::from_bytes(&section(SectionId::MapEntity))
        .expect("map entities")
        .entries;
    let groups = AssembliesSection::from_bytes(&section(SectionId::Assemblies)).expect("groups");

    let mut found = Table::new();
    let mut hold = |from: &str, key: String, reaches: String| {
        let known = found.insert((from.to_string(), key), reaches.clone());
        assert!(known.is_none_or(|known| known == reaches), "{from}");
    };
    // A mover's nodes: its `path`, then each waypoint's `next`.
    for mover in &movers {
        let nodes: Vec<&str> = mover.nodes.iter().map(|node| placed(node.origin)).collect();
        hold(&mover.name, "path".to_string(), nodes[0].to_string());
        for step in nodes.windows(2) {
            hold(step[0], "next".to_string(), step[1].to_string());
        }
    }
    for held in &teleporters {
        let from = label(held.source_entity);
        let to = placed(held.destination_origin).to_string();
        hold(from, "target".to_string(), to);
        if held.mode == TeleportMode::Seamless {
            let landmark = placed(held.landmark_origin).to_string();
            hold(from, "landmark".to_string(), landmark);
        }
    }
    for held in &links {
        let from = label(held.source_entity);
        let to = placed(held.target_origin).to_string();
        hold(from, "target".to_string(), to);
        let landmark = placed(held.landmark_origin).to_string();
        hold(from, "landmark".to_string(), landmark);
        for tag in &held.ghost_tags {
            let ghosted = movers.iter().filter(|mover| mover.tags.contains(tag));
            let ghosted: BTreeSet<&str> = ghosted.map(|mover| mover.name.as_str()).collect();
            let ghosted: Vec<&str> = ghosted.into_iter().collect();
            hold(from, format!("ghost_tags {tag}"), ghosted.join(","));
        }
    }
    for held in &seams {
        let landmark = placed(held.landmark_origin).to_string();
        hold(label(held.source_entity), "landmark".to_string(), landmark);
    }
    // The records a trigger's tag reaches, as the engine asks for them.
    let holds = |group: u32, table: AssemblyTable, place: usize| {
        let parent = |&group: &u32| groups.assemblies[group as usize].parent;
        let mut around = std::iter::successors(groups.group_of(table, place), parent);
        around.any(|around| around == group)
    };
    for (place, trigger) in triggers.iter().enumerate() {
        let own = groups.group_of(AssemblyTable::Triggers, place);
        let near = |table: AssemblyTable, place: usize| match (trigger.target_scope, own) {
            (TargetScope::Map, _) => true,
            (TargetScope::Group, own) => holds(own.expect("a group"), table, place),
        };
        let driven = movers.iter().enumerate().filter(|&(place, mover)| {
            mover.tags.contains(&trigger.target_tag) && near(AssemblyTable::Movers, place)
        });
        let driven: Vec<_> = driven.map(|(_, mover)| mover).collect();
        let others = placements.iter().enumerate().filter(|&(place, entity)| {
            ["projectile_trap", "entity_spawner", "ai_attack_pool"]
                .contains(&entity.classname.as_str())
                && entity.tags.contains(&trigger.target_tag)
                && near(AssemblyTable::MapEntities, place)
        });
        let mut reached: BTreeSet<&str> = driven.iter().map(|mover| mover.name.as_str()).collect();
        reached.extend(others.map(|(_, entity)| placed(entity.origin)));
        let reached: Vec<&str> = reached.into_iter().collect();
        hold(&trigger.name, "target_tag".to_string(), reached.join(","));
        if trigger.command_arg.is_empty() {
            continue;
        }
        for mover in driven {
            let named = |node: &&KinematicPathNode| node.name == trigger.command_arg;
            let node = mover.nodes.iter().find(named);
            let node = node.map_or("-", |node| placed(node.origin));
            hold(
                &trigger.name,
                format!("command_arg@{}", mover.name),
                node.to_string(),
            );
        }
    }

    let table = fixture("references.tsv");
    let expected: Table = table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let [from, key, token, reaches] = line.split('\t').collect::<Vec<_>>()[..] else {
                panic!("{line}");
            };
            let key = match (key, token.split_once('@')) {
                // No level says who an enemy is, or which set a spawn joins.
                ("member_tag" | "checkpoint", _) => return None,
                ("ghost_tags", _) => format!("{key} {token}"),
                (_, Some((_, mover))) => format!("{key}@{mover}"),
                _ => key.to_string(),
            };
            // A tag's targets stand in several tables, so by name.
            let mut reaches: Vec<&str> = reaches.split(',').collect();
            reaches.sort_unstable();
            Some(((from.to_string(), key), reaches.join(",")))
        })
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn the_compiler_refuses_what_the_tool_says_reaches_no_target() {
    let text = fixture("references.map");
    let table = fixture("references-refused.tsv");
    let folder = tempfile::tempdir().expect("a temp dir");
    let map = folder.path().join("refused.map");
    for row in table.lines().filter(|line| !line.starts_with('#')) {
        let [old, new, _, _, _, says] = row.split('\t').collect::<Vec<_>>()[..] else {
            panic!("{row}");
        };
        let edited = text.replacen(&old.replace("\\n", "\n"), &new.replace("\\n", "\n"), 1);
        assert_ne!(edited, text, "{row}");
        std::fs::write(&map, edited).expect("the map writes");
        let output = compile(&map, &["--leaks"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{row}\n{stderr}");
        assert!(stderr.contains(says), "`{says}` for {row}\n{stderr}");
    }
}
