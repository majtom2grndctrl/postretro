//! The rule on protected values: over every kind of reference, by `place`,
//! `set` and recipe, and that the ways out a refusal names work as written.
//!
//! See: context/lib/testing_guide.md

mod cases;

use crate::map::fgd::Definitions;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::test_mod::Mod;
use crate::map::prefab::{Rebuilt, mends};
use crate::map::test_maps::{map, parse, worldspawn};
use crate::map::verbs::edit::refs_scope_tests::{Keys, held};
use crate::map::view::View;
use cases::{Case, Ways, cases};

pub(super) const PREFAB: &str = "prefabs/door.prefab.map";
const MAP: &str = "maps/hall.map";
const RECIPE: &str = "maps/both.recipe";

/// The second instance of the map, by its entity `label`.
pub(super) fn second(label: &str) -> String {
    format!("group#2/label:{label}")
}

/// A solid or a point of the prefab, called by its label.
fn part(class: &str, label: &str, x: f64, keys: Keys<'_>) -> String {
    let solid = [
        "kinematic_mover",
        "switch",
        "level_seam",
        "trigger_teleport",
    ];
    held(class, label, "", x, solid.contains(&class), keys)
}

pub(super) fn protects(keys: &'static str) -> (&'static str, &'static str) {
    ("_tb_protected_properties", keys)
}

fn door(keys: Keys<'_>) -> String {
    let own = [("name", "door"), ("path", "shut")];
    part("kinematic_mover", "leaf", 0.0, &[&own[..], keys].concat())
}

fn path(keys: Keys<'_>) -> Vec<String> {
    let shut = [&[("name", "shut"), ("next", "open")][..], keys].concat();
    vec![
        part("kinematic_waypoint", "shut", 0.0, &shut),
        part("kinematic_waypoint", "open", 32.0, &[("name", "open")]),
    ]
}

fn switch(keys: Keys<'_>) -> String {
    let own = [("target_tag", "door"), ("command", "start")];
    part("switch", "button", 64.0, &[&own[..], keys].concat())
}

const SCOPED: (&str, &str) = ("target_scope", "group");

/// The door prefab: a door, its path, a lamp that rides it, and a switch
/// for the doors of its group, with `door` and `button` as more keys.
pub(super) fn doors(on_door: Keys<'_>, on_button: Keys<'_>) -> Vec<String> {
    let mut parts = vec![door(&[&[("_tags", "door")][..], on_door].concat())];
    parts.extend(path(&[]));
    let lamp = [
        ("light", "200"),
        ("_falloff_range", "64"),
        protects("light"),
    ];
    parts.push(part("light_dynamic", "lamp", 16.0, &lamp));
    parts.push(switch(&[&[SCOPED][..], on_button].concat()));
    parts
}

/// A mod with `parts` as its prefab `door`, and an empty map.
fn hall(parts: &[String]) -> Mod {
    let hall = Mod::new();
    hall.write(PREFAB, &prefab(parts));
    hall.write(MAP, &map(&[worldspawn(&[])]));
    hall
}

fn prefab(parts: &[String]) -> String {
    map(&[&[worldspawn(&[])], parts].concat())
}

const FIRST: [&str; 4] = [MAP, "door", "--at", "0,0,0"];
const SECOND: [&str; 4] = [MAP, "door", "--at", "0,512,0"];

/// The run writes; what it says beside its report.
#[track_caller]
fn wrote(hall: &Mod, verb: &str, words: &[&str]) -> String {
    let output = hall.run(verb, words);
    assert_eq!(output.code, 0, "{verb} {words:?}: {}", output.stderr);
    output.stdout + &output.stderr
}

/// The run refuses, says each of `says` and writes nothing.
#[track_caller]
fn refused(hall: &Mod, verb: &str, words: &[&str], says: &[&str]) -> String {
    let before = hall.read(MAP);
    let output = hall.run(verb, words);
    assert_eq!(output.code, 1, "{verb} {words:?}: {output:?}");
    for word in says {
        assert!(output.stderr.contains(word), "{word}: {}", output.stderr);
    }
    assert_eq!(hall.read(MAP), before, "{verb} {words:?} wrote");
    output.stderr
}

/// Two instances with the prefab's own values.
pub(super) fn twice(parts: &[String]) -> Mod {
    let hall = hall(parts);
    wrote(&hall, "place", &FIRST);
    wrote(&hall, "place", &SECOND);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    hall
}

/// The commands `text` quotes, in order, each as its words.
pub(in crate::map::verbs::edit) fn commands(text: &str) -> Vec<Vec<String>> {
    let quoted = text.split('`').skip(1).step_by(2);
    quoted.map(words).collect()
}

/// The words of a command whose only quotes are single ones.
fn words(command: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    for (at, part) in command.split('\'').enumerate() {
        if at % 2 == 1 {
            words.last_mut().expect("a word").push_str(part);
            continue;
        }
        for (at, part) in part.split(' ').enumerate() {
            if at > 0 {
                words.push(String::new());
            }
            words.last_mut().expect("a word").push_str(part);
        }
    }
    words
}

/// Run each command, then `place` the second instance with the parameters
/// quoted among them, bar those named with no value to leave out.
pub(super) fn run_all(hall: &Mod, commands: &[Vec<String>]) {
    let mut given: Vec<&str> = Vec::new();
    let mut places = false;
    for command in commands {
        let words: Vec<&str> = command.iter().map(String::as_str).collect();
        match words[..] {
            [word] => {
                places = true;
                given.extend(word.contains('=').then_some(word));
            }
            _ => {
                wrote(hall, words[0], &words[1..]);
            }
        }
    }
    if places {
        wrote(hall, "place", &[&SECOND[..], &given].concat());
    }
}

/// The two ways out of a refusal, or its one.
pub(super) fn ways(refusal: &str) -> Vec<Vec<Vec<String>>> {
    let (_, ways) = refusal
        .split_once("Either ")
        .or_else(|| refusal.split_once("with no other: "))
        .or_else(|| refusal.split_once("reaches; "))
        .expect("a way out");
    let ways = ways.lines().next().unwrap_or_default();
    ways.split("; or ").map(commands).collect()
}

/// `way` with each name it leaves to the caller given.
fn chosen(way: &[Vec<String>]) -> Vec<Vec<String>> {
    let word = |word: &String| word.replace("<name>", "bell").replace("<name2>", "horn");
    let command = |words: &Vec<String>| words.iter().map(word).collect();
    way.iter().map(command).collect()
}

#[test]
fn the_way_that_gives_a_label_goes_on_with_it() {
    // The lamp stands for any other entity that has the switch's label.
    let mut shared = doors(&[protects("_tags")], &[]);
    shared[3] = part(
        "light_dynamic",
        "button",
        16.0,
        &[("light", "200"), ("_falloff_range", "64")],
    );
    // Two switches in groups on one link, which a `set` reaches together.
    let linked = |hall: &Mod| {
        wrote(hall, "group", &[PREFAB, "class:switch", "--name", "post"]);
        let clone = ["--linked", "--by", "0,128,0"];
        wrote(
            hall,
            "clone",
            &[&[PREFAB, "group:post"][..], &clone].concat(),
        );
    };
    let plain = [
        vec![door(&[("_tags", "door"), protects("_tags")]), switch(&[])],
        path(&[]),
    ];
    for (parts, change) in [
        (shared, None),
        (plain.concat(), Some(&linked as &dyn Fn(&Mod))),
    ] {
        let hall = hall(&parts);
        if let Some(change) = change {
            change(&hall);
        }
        wrote(&hall, "place", &FIRST);
        let bad = [&SECOND[..], &["leaf._tags=door_east"]].concat();
        let told = refused(&hall, "place", &bad, &["cannot hold", "<name>.target_tag="]);
        assert_eq!(told.contains("`unlink "), change.is_some(), "{told}");
        // Of two that share it, one is left with the label.
        let kept = told.contains("button.target_tag");
        assert_eq!(kept, change.is_some(), "{told}");
        run_all(&hall, &chosen(&ways(&told)[1]));
        assert_eq!(hall.alike(MAP), ["outdated", "current"], "{told}");
    }
}

/// The mod of the case `name`, and the words of a `place` it refuses.
pub(super) fn unholdable(name: &str) -> (Mod, Vec<&'static str>) {
    let case = cases().into_iter().find(|case| case.name == name);
    let case = case.expect("a case");
    (hall(&case.prefab), [&FIRST[..], &[case.bad]].concat())
}

#[test]
fn a_protected_value_cuts_no_reference_inside() {
    for case in cases() {
        let Case {
            name,
            bad,
            cut,
            ways: offered,
            ..
        } = case;
        println!("{name}");
        let (label, given) = bad.split_once('.').expect("a parameter");
        let says = [cut, "cannot hold", "a protected value never changes"];

        // Each way out, run as written on the mod that names it.
        for way in 0..1 + usize::from(offered == Ways::Either) {
            let hall = hall(&case.prefab);
            wrote(&hall, "place", &FIRST);
            let told = refused(&hall, "place", &[&SECOND[..], &[bad]].concat(), &says);
            let ways = ways(&told);
            assert_eq!(ways.len(), 1 + usize::from(offered == Ways::Either));
            assert_eq!(
                told.contains("The old tag cannot stay"),
                offered == Ways::Both
            );
            run_all(&hall, &ways[way]);
            // The first is outdated where the prefab protects a key more.
            let states = hall.alike(MAP);
            assert_eq!(states.len(), 2);
            assert_eq!(states[1], "current", "{told}");
        }

        let set = twice(&case.prefab);
        let told = refused(&set, "set", &[MAP, &second(label), given], &says);
        assert_eq!(ways(&told).len(), 1 + usize::from(offered == Ways::Either));
        assert_eq!(
            told.contains("The old tag cannot stay"),
            offered == Ways::Both
        );
        if offered != Ways::Both {
            run_all(&set, &ways(&told)[0]);
            assert_eq!(set.alike(MAP), ["current"; 2], "{told}");
        }
        if offered != Ways::Keep {
            let both = ways(&told).pop().expect("a way");
            let mut verbs: Vec<&str> = both.iter().map(|words| words[0].as_str()).collect();
            verbs.dedup();
            assert_eq!(verbs, ["protect", "update-prefabs", "set"], "{told}");
        }
    }
}

#[test]
fn a_door_keeps_the_tag_its_own_switch_says() {
    let set = hall(&doors(&[protects("_tags")], &[]));
    wrote(&set, "place", &FIRST);
    let both = [&SECOND[..], &["leaf._tags=door door_east"]].concat();
    let told = wrote(&set, "place", &both);
    assert!(!told.contains("warning"), "{told}");
    assert_eq!(set.alike(MAP), ["current"; 2]);
    let says = ["label:button", "target_tag = door", "door door_east"];
    let leaf = second("leaf");
    refused(&set, "set", &[MAP, &leaf, "_tags=door_east"], &says);
    let says = ["no `_tags` on", "target_tag = door", "_tags=door` keeps"];
    refused(&set, "unset", &[MAP, &leaf, "_tags"], &says);
    // A run that changes no protected value a reference reads is not judged.
    wrote(&set, "set", &[MAP, &second("lamp"), "light=300"]);
}

#[test]
fn a_reference_with_its_own_key_protected_is_the_instances_to_give() {
    let parts = doors(&[protects("_tags")], &[protects("target_tag")]);
    let (tags, target) = ("_tags=door_east", "target_tag=door_east");
    let placed = hall(&parts);
    wrote(&placed, "place", &FIRST);
    let both = ["leaf._tags=door_east", "button.target_tag=door_east"];
    let told = wrote(&placed, "place", &[&SECOND[..], &both].concat());
    assert!(!told.contains("warning"), "{told}");

    // One recipe is judged on the map its last line leaves.
    let set = twice(&parts);
    let (leaf, button) = (second("leaf"), second("button"));
    set.write(
        RECIPE,
        &format!("set {leaf} {tags}\nset {button} {target}\n"),
    );
    let told = wrote(&set, "apply", &[MAP, RECIPE]);
    assert!(!told.contains("warning"), "{told}");
    assert_eq!(set.alike(MAP), ["current"; 2]);

    // The door's alone: each writes, and what it names mends it.
    let one = hall(&parts);
    wrote(&one, "place", &FIRST);
    let placed = wrote(&one, "place", &[&SECOND[..], &both[..1]].concat());
    let set = twice(&parts);
    let given = wrote(&set, "set", &[MAP, &leaf, tags]);
    for (hall, told) in [(one, placed), (set, given)] {
        assert!(told.contains("target_tag = door no longer"), "{told}");
        assert_eq!(told.matches("no longer reaches").count(), 1, "{told}");
        let mend = commands(&told);
        let mend = mend.iter().find(|words| words[0] == "set");
        let mend: Vec<&str> = mend.expect("a `set`").iter().map(String::as_str).collect();
        assert!(mend.last().is_some_and(|word| *word == target), "{told}");
        let told = wrote(&hall, "set", &mend[1..]);
        assert!(!told.contains("warning"), "{told}");
        assert_eq!(hall.alike(MAP), ["current"; 2]);
    }
}

#[test]
fn what_no_reference_inside_reached_is_not_judged() {
    let tags = [("_tags", "pack"), protects("_tags")];
    let pool = || part("ai_attack_pool", "pool", 0.0, &[("member_tag", "pack")]);
    let lamp = [&[("light", "200"), ("_falloff_range", "64")][..], &tags].concat();
    let nest = [&[("spawned_tags", "pack")][..], &tags].concat();
    let seam = [
        ("name", "east"),
        ("level", "yard"),
        ("spawn", "west"),
        protects("name"),
    ];
    for (prefab, given) in [
        // The class of neither is an enemy's.
        (
            vec![pool(), part("light", "lamp", 32.0, &lamp)],
            "lamp._tags",
        ),
        (
            vec![pool(), part("entity_spawner", "nest", 32.0, &nest)],
            "nest._tags",
        ),
        // The switch is for a door elsewhere in the map.
        (
            [
                vec![door(&[("_tags", "lift"), protects("_tags")]), switch(&[])],
                path(&[]),
            ]
            .concat(),
            "leaf._tags",
        ),
        // A script reads this one.
        (
            vec![
                part("level_seam", "seam", 0.0, &seam),
                part("player_spawn", "spawn", 64.0, &[("checkpoint", "boss")]),
            ],
            "seam.name",
        ),
    ] {
        let hall = hall(&prefab);
        wrote(&hall, "place", &FIRST);
        let value = format!("{given}=other");
        wrote(&hall, "place", &[&SECOND[..], &[&value]].concat());
        let (label, key) = given.split_once('.').expect("a parameter");
        wrote(
            &hall,
            "set",
            &[MAP, &second(label), &format!("{key}=another")],
        );
        assert_eq!(hall.alike(MAP), ["current"; 2], "{given}");
    }
}

/// The hall with the door of its second instance as an editor save left it,
/// answering to `tags`.
pub(super) fn saved_with(tags: &str) -> Mod {
    let hall = twice(&doors(&[protects("_tags")], &[]));
    let text = hall.read(MAP);
    let last = text.rfind("\"_tags\" \"door\"").expect("the door");
    let (before, after) = text.split_at(last);
    let after = after.replacen("\"door\"", &format!("\"{tags}\""), 1);
    hall.write(MAP, &format!("{before}{after}"));
    hall
}

#[test]
fn a_value_an_editor_left_holds_back_no_other_and_is_mended() {
    let hall = saved_with("door_east");
    let leaf = second("leaf");
    wrote(&hall, "set", &[MAP, &second("lamp"), "light=300"]);
    // Another that cuts it too, then the one its refusal names.
    let told = refused(&hall, "set", &[MAP, &leaf, "_tags=door_west"], &["Either"]);
    assert!(told.contains("door door_west"), "{told}");
    wrote(&hall, "set", &[MAP, &leaf, "_tags=door door_east"]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

/// What becomes of the prefab after both instances are placed.
fn since(hall: &Mod, change: &str) {
    let prefab = hall.read(PREFAB);
    match change {
        "missing" => std::fs::remove_file(hall.path(PREFAB)).expect("removes"),
        "edited" => {
            // Moved in the map alone, so it is no version of the prefab.
            wrote(hall, "move", &[MAP, &second("open"), "0,0,8"]);
            hall.write(PREFAB, &prefab.replace("\"64\"", "\"96\""));
        }
        _ => hall.write(PREFAB, &prefab.replace("\"64\"", "\"96\"")),
    }
}

#[test]
fn an_instance_of_no_present_version_is_held_against_what_it_was() {
    for (change, state) in [
        ("missing", "no usable prefab"),
        ("edited", "edited"),
        ("outdated", "outdated"),
    ] {
        println!("{change}");
        let hall = saved_with("door");
        since(&hall, change);
        let states = hall.states(MAP);
        assert!(states[1].0.contains(state), "{change}: {states:?}");
        let leaf = second("leaf");
        let told = refused(
            &hall,
            "set",
            &[MAP, &leaf, "_tags=door_east"],
            &["target_tag = door", "'switch["],
        );
        let ways = ways(&told);
        run_all(&hall, &ways[0]);
        // A rebuild would lose what an edited instance holds, and one with no
        // prefab has none, so each protects the key where it stands.
        let updates = ways[1].iter().any(|words| words[0] == "update-prefabs");
        assert_eq!(updates, change == "outdated", "{told}");
        if !updates {
            run_all(&hall, &ways[1]);
        }
        let hall = saved_with("door_east");
        since(&hall, change);
        // It cut nothing that still reached the door.
        wrote(&hall, "set", &[MAP, &leaf, "_tags=door_west"]);
        wrote(&hall, "set", &[MAP, &leaf, "_tags=door door_west"]);
        refused(&hall, "set", &[MAP, &leaf, "_tags=door_west"], &["Either"]);
    }
}

#[test]
fn a_set_that_a_rebuild_makes_right_names_the_update() {
    let parts = [vec![door(&[])], path(&[protects("name")])].concat();
    let renamed = |hall: &Mod| {
        let renamed = hall.read(PREFAB).replace("\"shut\"", "\"closed\"");
        // The label is what the instance and the prefab are matched by.
        let renamed = renamed.replace("\"label\" \"closed\"", "\"label\" \"shut\"");
        hall.write(PREFAB, &renamed);
    };
    let hall = twice(&parts);
    renamed(&hall);
    let shut = second("shut");
    let told = wrote(&hall, "set", &[MAP, &shut, "name=closed"]);
    assert!(told.contains("warning: "), "{told}");
    assert!(told.contains("`update-prefabs door "), "{told}");
    assert!(told.contains("path = shut"), "{told}");
    // Any other name stays wrong once rebuilt.
    let hall = twice(&parts);
    renamed(&hall);
    refused(
        &hall,
        "set",
        &[MAP, &second("shut"), "name=ajar"],
        &["path = shut", "cannot hold"],
    );
}

#[test]
fn a_rebuild_that_would_cut_a_reference_is_read_with_its_mend() {
    let hall = saved_with("door door_east");
    // The prefab's door and switch take a new tag between them.
    let prefab = hall.read(PREFAB).replace("\"door\"", "\"gate\"");
    let (map, prefab) = (parse(&hall.read(MAP)), parse(&prefab));
    let (view, definitions) = (View::of(&map), Definitions::of(None));
    let held = |group: usize| {
        let rebuilt = Rebuilt::of(&view, group, &View::of(&prefab));
        let compared = rebuilt.compared(&definitions);
        let mends = compared.map_or_else(Vec::new, |compared| mends(&compared.cuts(0)));
        let mends = mends.into_iter().map(|mend| {
            let at = map.entity_position(mend.entity).expect("in the map");
            let label = map.entities[at].property("label").expect("a label");
            (label.to_string(), mend.key, mend.value)
        });
        mends.collect::<Vec<_>>()
    };
    let mend = |value: &str| {
        vec![(
            "leaf".to_string(),
            "_tags".to_string(),
            Some(value.to_string()),
        )]
    };
    assert_eq!(held(0), mend("gate door"));
    assert_eq!(held(1), mend("gate door door_east"));
}

#[test]
fn a_set_over_linked_copies_judges_each() {
    let parts = doors(&[protects("_tags")], &[]);
    let hall = hall(&parts);
    wrote(&hall, "place", &FIRST);
    wrote(
        &hall,
        "clone",
        &[MAP, "group#1", "--linked", "--by", "0,512,0"],
    );
    let leaves = [MAP, "class:kinematic_mover", "--all"];
    let told = refused(
        &hall,
        "set",
        &[&leaves[..], &["_tags=door_east"]].concat(),
        &["group#1", "group#2"],
    );
    assert_eq!(told.matches("cannot hold").count(), 2, "{told}");
    wrote(
        &hall,
        "set",
        &[&leaves[..], &["_tags=door door_east"]].concat(),
    );
    assert_eq!(hall.alike(MAP), ["current"; 2]);
}

#[test]
fn a_second_instance_warns_over_a_path_into_the_first() {
    let hall = hall(&doors(&[], &[]));
    let loose = part("kinematic_mover", "loose", 256.0, &[("path", "shut")]);
    hall.write(MAP, &map(&[worldspawn(&[]), loose]));
    wrote(&hall, "place", &FIRST);
    let told = wrote(&hall, "place", &SECOND);
    assert!(told.contains("warning: label:loose: path = shut"), "{told}");
    assert_eq!(told.matches("warning: ").count(), 1, "{told}");
}

/// `parts` with every reference a key of theirs states protected too.
fn giving(parts: &[String]) -> Vec<String> {
    const KEYS: [&str; 11] = [
        "target_tag",
        "ghost_tags",
        "member_tag",
        "path",
        "next",
        "command_arg",
        "carrier",
        "target",
        "landmark",
        "checkpoint",
        "seam",
    ];
    let protect = |part: &String| {
        let stated = KEYS
            .iter()
            .filter(|key| part.contains(&format!("\"{key}\" ")));
        let mut keys: Vec<&str> = stated.copied().collect();
        const PROTECTED: &str = "\"_tb_protected_properties\" \"";
        if let Some((before, after)) = part.split_once(PROTECTED) {
            keys.push("");
            return format!("{before}{PROTECTED}{}{after}", keys.join(";"));
        }
        let given = format!("{PROTECTED}{}\"\n\"label\"", keys.join(";"));
        if keys.is_empty() {
            return part.clone();
        }
        part.replacen("\"label\"", &given, 1)
    };
    parts.iter().map(protect).collect()
}

#[test]
fn each_reference_with_its_own_key_protected_is_named_to_give() {
    for case in cases() {
        println!("{}", case.name);
        // A second waypoint of the name is two for the path that was given.
        if case.ways == Ways::Keep {
            continue;
        }
        let parts = giving(&case.prefab);
        let placed = hall(&parts);
        wrote(&placed, "place", &FIRST);
        let on_place = wrote(&placed, "place", &[&SECOND[..], &[case.bad]].concat());
        let set = twice(&parts);
        let (label, given) = case.bad.split_once('.').expect("a parameter");
        let on_set = wrote(&set, "set", &[MAP, &second(label), given]);
        for (hall, told) in [(placed, on_place), (set, on_set)] {
            assert!(
                told.contains(&format!("{} no longer reaches", case.cut)),
                "{told}"
            );
            let sets: Vec<_> = commands(&told)
                .into_iter()
                .filter(|words| words[0] == "set")
                .collect();
            let warned = |told: &str| {
                let lines = told.lines().filter(|line| line.contains("warning: "));
                // A project's class, whose definitions this mod lacks.
                lines.filter(|line| !line.contains("engine FGD")).count()
            };
            assert_eq!(sets.len(), warned(&told), "{told}");
            let mut told = String::new();
            for words in &sets {
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                told = wrote(&hall, "set", &words[1..]);
            }
            assert_eq!(warned(&told), 0, "{told}");
            assert_eq!(hall.alike(MAP), ["current"; 2], "{told}");
        }
    }
}

#[test]
fn a_rename_with_its_references_is_the_prefabs_to_make() {
    let parts = [vec![door(&[])], path(&[protects("name")])].concat();
    let hall = twice(&parts);
    let shut = second("shut");
    let told = refused(
        &hall,
        "set",
        &[MAP, &shut, "name=closed", "--with-refs"],
        &[
            "path = closed would reach",
            "does not with the prefab's own",
        ],
    );
    let ways = ways(&told);
    let last = ways[1].last().expect("a command").last().expect("a word");
    assert_eq!(last, "path=closed", "{told}");
}

#[test]
fn a_name_given_back_leaves_no_reference_unsaid() {
    // Of two waypoints, the instance names one for the other.
    let parts = [vec![door(&[])], path(&[protects("name")])].concat();
    let mut parts = parts;
    parts[2] = part(
        "kinematic_waypoint",
        "open",
        32.0,
        &[("name", "open"), protects("name")],
    );
    let hall = twice(&parts);
    let text = hall.read(MAP);
    let (first, last) = text.split_at(text.rfind("\"name\" \"shut\"").expect("a waypoint"));
    let last = last.replacen("\"name\" \"open\"", "\"name\" \"shut\"", 1);
    let last = last.replacen("\"name\" \"shut\"", "\"name\" \"away\"", 1);
    hall.write(MAP, &format!("{first}{last}"));
    refused(
        &hall,
        "set",
        &[MAP, &second("open"), "name=open"],
        &["path = shut", "--with-refs"],
    );
}

// Regression: both were `label:shut`, with no word on which file each is in.
#[test]
fn a_refusal_says_which_file_two_of_one_address_are_in() {
    let hall = hall(&[vec![door(&[])], path(&[protects("name")])].concat());
    let own = held(
        "kinematic_waypoint",
        "shut",
        "",
        900.0,
        false,
        &[("name", "shut")],
    );
    hall.write(MAP, &map(&[worldspawn(&[]), own]));
    let file = hall.path(MAP).display().to_string();
    let says = format!(
        "would reach label:shut of {}, not label:shut of prefab `door`",
        shell_word(&file)
    );
    let bad = [&FIRST[..], &["shut.name=closed"]].concat();
    refused(&hall, "place", &bad, &[&says]);
}
