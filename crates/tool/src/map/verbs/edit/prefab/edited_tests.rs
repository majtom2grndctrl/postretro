//! What an edit inside a prefab instance warns of.
//!
//! See: context/lib/testing_guide.md

use super::place_tests::value;
use super::values_tests::commands;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::test_mod::{Mod, as_printed, command_words};
use crate::map::test_maps::{entity, map, plain, worldspawn};

const PREFAB: &str = "prefabs/lamp.prefab.map";
const MAP: &str = "maps/hall.map";
const LAMP: &str = "light@0,256,16";
const SHELF_TOP: &str = "brush[0,256,0..64,320,8]:+z";

fn light(y: u32, keys: &[(&str, &str)]) -> String {
    let origin = format!("0 {y} 16");
    let own = [
        ("classname", "light"),
        ("origin", origin.as_str()),
        ("light", "300"),
        ("_falloff_range", "256"),
    ];
    entity(1, &[&own[..], keys].concat(), &[])
}

/// A prefab of a shelf and a light with `keys`, and an instance 256 along y,
/// named for the prefab's version now.
fn hall(keys: &[(&str, &str)]) -> Mod {
    let hall = Mod::new();
    let shelf = |y: f64| plain([0.0, y, 0.0], [64.0, y + 64.0, 8.0]);
    let prefab = map(&[
        worldspawn(&[]).replace(
            "\n}\n",
            &format!("\n// brush 0\n{{\n{}}}\n}}\n", shelf(0.0)),
        ),
        light(0, keys),
    ]);
    hall.write(PREFAB, &prefab);
    let name = format!("prefab:lamp@{}", crate::map::prefab::version_of(&prefab));
    let group = [
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name.as_str()),
        ("_tb_id", "3"),
        ("_tb_linked_group_id", "one"),
        ("_tb_transformation", "1 0 0 0 0 1 0 256 0 0 1 0 0 0 0 1"),
    ];
    let inside = [keys, &[("_tb_group", "3")]].concat();
    hall.write(
        MAP,
        &map(&[
            worldspawn(&[]),
            entity(1, &group, &[shelf(256.0)]),
            light(256, &inside),
        ]),
    );
    assert_eq!(hall.alike(MAP), ["current"]);
    hall
}

/// The warnings of a run that writes.
fn warned(hall: &Mod, verb: &str, words: &[&str]) -> String {
    let output = hall.run(verb, words);
    assert_eq!(output.code, 0, "{verb} {words:?}: {}", output.stderr);
    output.stderr
}

const LABEL: (&str, &str) = ("label", "bulb");
const PROTECTS: (&str, &str) = ("_tb_protected_properties", "light");

#[test]
fn an_edit_in_an_instance_names_the_prefab_file() {
    let file = format!("{} does not hold this edit", as_printed(PREFAB));
    let hall1 = hall(&[LABEL]);
    let told = warned(&hall1, "push", &[MAP, SHELF_TOP, "8"]);
    assert!(told.contains(&file), "{told}");
    assert!(told.contains("--overwrite` saves it there"), "{told}");
    assert!(!told.contains("`protect"), "{told}");

    // Each verb that leaves the instance as it was says nothing.
    let hall2 = hall(&[LABEL]);
    for (verb, words) in [
        ("move", &["group#3", "0,64,0"][..]),
        ("rotate", &["group#3", "90"]),
        ("clone", &["group#3", "--linked", "--by", "0,512,0"]),
        (
            "add",
            &["light", "--origin", "0,900,0", "_falloff_range=64"],
        ),
    ] {
        let told = warned(&hall2, verb, &[&[MAP][..], words].concat());
        assert!(!told.contains("instance of prefab"), "{verb}: {told}");
    }
}

#[test]
fn a_protected_key_is_no_edit_of_the_prefab() {
    let hall = hall(&[LABEL, PROTECTS]);
    let told = warned(&hall, "set", &[MAP, LAMP, "light=450"]);
    assert!(!told.contains("instance of prefab"), "{told}");
    // Nor while another edit stands in the same instance.
    let told = warned(&hall, "set", &[MAP, LAMP, "_falloff_range=128"]);
    assert!(told.contains("instance of prefab"), "{told}");
    let told = warned(&hall, "set", &[MAP, LAMP, "light=460"]);
    assert!(!told.contains("instance of prefab"), "{told}");
    // Put back, it holds what the prefab does.
    let told = warned(&hall, "set", &[MAP, LAMP, "_falloff_range=256"]);
    assert!(!told.contains("instance of prefab"), "{told}");
    assert_eq!(hall.alike(MAP), ["current"]);
}

#[test]
fn a_key_edit_names_the_way_to_a_value_of_its_own() {
    let labelled = hall(&[LABEL]);
    let told = warned(&labelled, "set", &[MAP, LAMP, "light=450"]);
    assert!(
        told.contains("For a value of this instance's own: `protect "),
        "{told}"
    );
    assert!(
        told.contains(" label:bulb light`, then that `extract`"),
        "{told}"
    );

    let bare = hall(&[]);
    let told = warned(&bare, "set", &[MAP, LAMP, "light=450"]);
    assert!(
        told.contains("label=<name>`, a name nothing else in it has, `protect "),
        "{told}"
    );
}

#[test]
fn an_edit_that_reached_linked_copies_names_them() {
    let hall = hall(&[LABEL]);
    let copy = ["group#3", "--linked", "--by", "0,512,0"];
    warned(&hall, "clone", &[&[MAP][..], &copy].concat());
    let told = warned(&hall, "set", &[MAP, LAMP, "light=450", "_color=1 0 0"]);
    assert_eq!(told.matches("instance of prefab").count(), 1, "{told}");
    assert!(told.contains("its linked copies took too ("), "{told}");
    assert!(told.contains(" light=300`"), "{told}");
    assert!(
        told.contains("`unset ") && told.contains(" _color`"),
        "{told}"
    );
}

#[test]
fn an_edit_in_an_outdated_instance_is_to_be_put_back() {
    let hall = hall(&[LABEL]);
    let prefab = hall.read(PREFAB);
    hall.write(PREFAB, &prefab.replace("\"256\"", "\"512\""));
    assert_eq!(hall.alike(MAP), ["outdated"]);
    let told = warned(&hall, "set", &[MAP, LAMP, "light=450"]);
    assert!(
        told.contains("put it back, run `update-prefabs lamp "),
        "{told}"
    );
    let told = warned(&hall, "set", &[MAP, LAMP, "light=300"]);
    assert!(!told.contains("instance of prefab"), "{told}");

    std::fs::remove_file(hall.path(PREFAB)).expect("removes");
    let told = warned(&hall, "set", &[MAP, LAMP, "light=450"]);
    assert!(told.contains("cannot be used"), "{told}");
}

#[test]
fn a_recipe_warns_once_of_an_instance() {
    let hall = hall(&[LABEL]);
    let lines = format!("set {LAMP} light=450\nset {LAMP} light=460\npush {SHELF_TOP} 8\n");
    hall.write("maps/hall.recipe", &lines);
    let told = warned(&hall, "apply", &[MAP, "maps/hall.recipe"]);
    assert_eq!(told.matches("instance of prefab").count(), 1, "{told}");
}

/// What a recipe of `lines` says of the instances it leaves edited, each file
/// of the mod named as [`Mod::run`] takes it.
fn applied(hall: &Mod, lines: &[&str]) -> String {
    hall.write("maps/hall.recipe", &(lines.join("\n") + "\n"));
    let told = warned(hall, "apply", &[MAP, "maps/hall.recipe"]);
    let warnings = told.lines().filter(|line| line.contains(" warning: "));
    let root = hall.path("").display().to_string();
    let within = |line: &str| {
        let files = [MAP, PREFAB].into_iter();
        files.fold(line.replace(&root, ""), |line, file| {
            line.replace(&as_printed(file), file)
        })
    };
    warnings.map(|line| within(line) + "\n").collect()
}

/// A recipe that places an instance and edits it says what the edit alone
/// says of one that stood, and only where the instance ends edited.
#[test]
fn a_recipe_warns_of_an_instance_it_placed() {
    const PLACE: &str = "place lamp --at 0,1024,0";
    let set = |key: &str| format!("set light@0,1024,16 {key}");
    let dim = set("_falloff_range=128");
    let single = hall(&[LABEL, PROTECTS]);
    warned(&single, "place", &[MAP, "lamp", "--at", "0,1024,0"]);
    let alone = applied(&single, &[&dim]);
    assert!(alone.contains("does not hold this edit"), "{alone}");

    let recipe = hall(&[LABEL, PROTECTS]);
    let told = applied(&recipe, &[PLACE, &dim]);
    assert_eq!(told, alone);
    assert_eq!(recipe.read(MAP), single.read(MAP));

    // A clone of the one placed is as much an instance the edit left.
    let copied = hall(&[LABEL, PROTECTS]);
    let lines = [
        "lamp = place lamp --at 0,1024,0",
        "clone @lamp --by 0,512,0",
        "set light@0,1536,16 _falloff_range=128",
    ];
    let told = applied(&copied, &lines);
    assert_eq!(told.matches("does not hold this edit").count(), 1, "{told}");
    assert_eq!(copied.alike(MAP), ["current", "current", "edited"]);

    // One placed where a line removed another has its own first state.
    let again = hall(&[LABEL, PROTECTS]);
    let lines = [
        "lamp = place lamp --at 0,1024,0",
        "remove @lamp",
        PLACE,
        &dim,
    ];
    assert_eq!(applied(&again, &lines), alone);

    let [bright, back] = [set("light=450"), set("_falloff_range=256")];
    for lines in [
        &[PLACE, &bright][..],
        &[PLACE, &dim, &back],
        &["lamp = place lamp --at 0,1024,0", &dim, "remove @lamp"],
    ] {
        let hall = hall(&[LABEL, PROTECTS]);
        assert!(!applied(&hall, lines).contains("warning"), "{lines:?}");
        assert!(hall.alike(MAP).iter().all(|state| state == "current"));
    }
}

/// The instances of the map, by descriptor.
fn instances(hall: &Mod) -> Vec<String> {
    let (_, listed) = hall.json("ls", &[MAP]);
    let groups = listed["files"][0]["groups"].as_array().expect("groups");
    let instances = groups
        .iter()
        .filter(|group| group.get("instance").is_some());
    let word = |group: &serde_json::Value| {
        shell_word(group["descriptor"].as_str().expect("one")).into_owned()
    };
    instances.map(word).collect()
}

/// [`hall`] with a second copy on the instance's link, and both by name.
fn linked(keys: &[(&str, &str)]) -> (Mod, String, String) {
    let hall = hall(keys);
    let copy = ["group#3", "--linked", "--by", "0,512,0"];
    warned(&hall, "clone", &[&[MAP][..], &copy].concat());
    let copies = instances(&hall);
    (hall, copies[0].clone(), copies[1].clone())
}

/// Run each command the warning gives for a value of the instance's own, then
/// the `extract` it names. Every instance of the map is then current.
fn take_steps(hall: &Mod, told: &str) {
    let line = told.lines().find(|line| line.contains(" own: "));
    let line = line.unwrap_or_else(|| panic!("no steps: {told}"));
    let (before, steps) = line.split_once(" own: ").expect("the steps");
    let (steps, _) = steps.split_once(", then that `extract`").expect("an end");
    let save = commands(before)
        .into_iter()
        .find(|words| words[0] == "extract");
    for command in commands(steps).into_iter().chain(save) {
        let words = command.iter().map(|word| {
            let word = word.replace("<name>", "glow");
            word.replace("<name2>", "sheen")
        });
        let words: Vec<String> = words.collect();
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        warned(hall, words[0], &words[1..]);
    }
    let current = vec!["current"; instances(hall).len()];
    assert_eq!(hall.alike(MAP), current, "{told}");
}

#[test]
fn the_copy_the_author_edited_keeps_the_value() {
    for keys in [&[LABEL][..], &[]] {
        for second in [false, true] {
            let (hall, one, other) = linked(keys);
            let (own, linked) = if second {
                (&other, &one)
            } else {
                (&one, &other)
            };
            let y = if second { 768 } else { 256 };
            let told = warned(
                &hall,
                "set",
                &[MAP, &format!("light@0,{y},16"), "light=450"],
            );
            let says = format!("warning: {own} is an instance");
            assert!(told.contains(&says), "{told}");
            assert!(told.contains(&format!("took too ({linked})")), "{told}");
            take_steps(&hall, &told);
            let mut values = ["450", "300"];
            if second {
                values.reverse();
            }
            assert_eq!(value(&hall, MAP, "light", "light"), values, "{told}");
            assert_eq!(value(&hall, PREFAB, "light", "light"), ["300"]);
        }
    }
}

#[test]
fn every_copy_a_batch_names_keeps_the_value() {
    let (hall, ..) = linked(&[LABEL]);
    let told = warned(&hall, "set", &[MAP, "class:light", "light=450", "--all"]);
    assert_eq!(told.matches("instance of prefab").count(), 1, "{told}");
    assert!(!told.contains("light=300"), "{told}");
    take_steps(&hall, &told);
    assert_eq!(value(&hall, MAP, "light", "light"), ["450"; 2]);
    // So does each that a term for what holds them all names.
    let (hall, ..) = linked(&[LABEL]);
    let told = warned(
        &hall,
        "set",
        &[MAP, "members:prefab*", "class:light", "light=450", "--all"],
    );
    take_steps(&hall, &told);
    assert_eq!(value(&hall, MAP, "light", "light"), ["450"; 2]);
}

#[test]
fn a_recipe_tells_whose_each_value_is() {
    // Each line edits another copy: the light is the second's.
    let (hall, ..) = linked(&[LABEL]);
    let lines = "push brush[0,256,0..64,320,8]:+z 8\nset light@0,768,16 light=450\n";
    hall.write("maps/hall.recipe", lines);
    let told = warned(&hall, "apply", &[MAP, "maps/hall.recipe"]);
    take_steps(&hall, &told);
    assert_eq!(value(&hall, MAP, "light", "light"), ["300", "450"]);

    // The copy the recipe made is the author's own as well.
    let hall = self::hall(&[LABEL]);
    let lines = "row = clone group#3 --linked --by 0,512,0\nset @row/label:bulb light=450\n";
    hall.write("maps/hall.recipe", lines);
    let told = warned(&hall, "apply", &[MAP, "maps/hall.recipe"]);
    take_steps(&hall, &told);
    assert_eq!(
        value(&hall, MAP, "light", "light"),
        ["300", "450"],
        "{told}"
    );
}

/// A line that moves the first copy, sets another key in it or groups it
/// says nothing of the value the second got.
#[test]
fn a_line_on_another_copy_owns_nothing_of_the_value() {
    let bright = |copy: &str| format!("set {copy}/label:bulb light=450");
    let clone = "a = clone group#3 --linked --by 0,512,0".to_string();
    for (other, range) in [
        ("move group#3 0,0,8", ["256"; 2]),
        ("rotate group#3 90", ["256"; 2]),
        ("group group#3 --name room", ["256"; 2]),
        ("set group#3/label:bulb _falloff_range=128", ["128", "256"]),
    ] {
        for before in [false, true] {
            let hall = hall(&[LABEL]);
            let (first, last) = match before {
                true => (other.to_string(), bright("@a")),
                false => (bright("@a"), other.to_string()),
            };
            let told = applied(&hall, &[&clone, &first, &last]);
            let kept = format!("{other} before: {before}: {told}");
            take_steps(&hall, &told);
            // By group, since one put in a room goes to the end of the file.
            let held = |key: &str| {
                ["group#3", "group#4"].map(|copy| {
                    let bulb = format!("{copy}/label:bulb");
                    let told = hall.run("get", &[MAP, &bulb, key]).stdout;
                    told.trim().to_string()
                })
            };
            assert_eq!(held("light"), ["300", "450"], "{kept}");
            assert_eq!(held("_falloff_range"), range, "{kept}");
        }
    }

    // Nor for a brush, where no key says whose it is.
    let hall = self::hall(&[LABEL]);
    let lines = [
        &clone,
        "push brush[0,768,0..64,832,8]:+z 8",
        "move group#3 0,0,8",
    ];
    let told = applied(&hall, &lines);
    let second = instances(&hall)[1].clone();
    assert!(
        told.contains(&format!("warning: {second} is an instance")),
        "{told}"
    );

    // Each copy given the value by a line that names it keeps it, though the
    // line changes nothing there.
    let both = "set group#3/label:bulb @a/label:bulb light=450".to_string();
    for (first, last) in [
        (bright("group#3"), bright("@a")),
        (bright("group#3"), both.clone()),
        (bright("@a"), both),
    ] {
        let hall = self::hall(&[LABEL]);
        let told = applied(&hall, &[&clone, &first, &last]);
        take_steps(&hall, &told);
        let held = value(&hall, MAP, "light", "light");
        assert_eq!(held, ["450"; 2], "{first}, {last}: {told}");
    }
}

/// No prefab holds an instance, so `extract` is named only once none is left.
#[test]
fn an_instance_put_in_another_is_ungrouped_before_a_save() {
    let hall = hall(&[LABEL]);
    let place = [MAP, "lamp", "--at", "0,1024,0"];
    warned(&hall, "place", &place);
    let told = warned(&hall, "put", &[MAP, "group#4", "--into", "group#3"]);
    assert!(!told.contains("--overwrite"), "{told}");
    assert!(told.contains("`check "), "{told}");

    let ways = |hall: &Mod| {
        let said = hall.run("check", &[MAP]).stdout;
        let said = said.lines().find(|line| line.contains("edited: "));
        let said = said.expect("a finding").to_string();
        let ways = said.split('`').skip(1).step_by(2);
        ways.map(str::to_string).collect::<Vec<_>>()
    };
    let run = |way: &str| {
        let words = command_words(way);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        warned(&hall, words[0], &words[1..]);
    };
    let first = ways(&hall);
    assert!(
        !first.iter().any(|way| way.starts_with("extract ")),
        "{first:?}"
    );
    let ungroup = first.iter().find(|way| way.starts_with("ungroup "));
    run(ungroup.expect("the way past it"));
    let then = ways(&hall);
    let save = then.iter().find(|way| way.starts_with("extract "));
    run(save.expect("the way to keep it"));
    assert_eq!(hall.alike(MAP), ["current"]);
}

#[test]
fn a_label_is_wanted_within_the_instance_alone() {
    let hall = hall(&[LABEL]);
    let copy = ["group#3", "--by", "0,512,0"];
    warned(&hall, "clone", &[&[MAP][..], &copy].concat());
    let room = [MAP, "group:prefab*", "--all", "--name", "room"];
    warned(&hall, "group", &room);
    let told = warned(&hall, "set", &[MAP, LAMP, "light=450"]);
    assert!(!told.contains("label=<name>"), "{told}");
    take_steps_of_one(&hall, &told);
    assert_eq!(value(&hall, MAP, "light", "light"), ["450", "300"]);
}

/// [`take_steps`], where another instance stands on a link of its own and
/// only an update makes it current.
fn take_steps_of_one(hall: &Mod, told: &str) {
    let steps = commands(told);
    let of = |verb: &str| steps.iter().find(|words| words[0] == verb).expect("a step");
    for words in [of("protect"), of("extract")] {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        warned(hall, words[0], &words[1..]);
    }
    assert_eq!(hall.alike(MAP), ["current", "outdated"]);
}

#[test]
fn linked_groups_that_share_a_label_are_unlinked_first() {
    let hall = hall(&[LABEL]);
    warned(&hall, "group", &[MAP, LAMP, "--name", "arm"]);
    warned(
        &hall,
        "clone",
        &[MAP, "group:arm", "--linked", "--by", "0,0,32"],
    );
    let told = warned(&hall, "set", &[MAP, LAMP, "light=450"]);
    assert!(told.contains("`unlink "), "{told}");
    take_steps(&hall, &told);
    let labels = value(&hall, PREFAB, "light", "label");
    assert_eq!(labels.iter().filter(|label| *label == "glow").count(), 1);
}

#[test]
fn an_undeclared_key_is_protected_with_the_flag_it_needs() {
    let extra = ("hum", "7");
    let hall = hall(&[LABEL, extra]);
    let told = warned(&hall, "unset", &[MAP, LAMP, "hum"]);
    assert!(told.contains(" hum --undeclared`"), "{told}");
    take_steps(&hall, &told);
    assert_eq!(value(&hall, MAP, "light", "hum"), ["absent"]);

    // The copy that gets it back needs the flag too.
    let (hall, ..) = linked(&[LABEL, extra]);
    let told = warned(&hall, "unset", &[MAP, LAMP, "hum"]);
    take_steps(&hall, &told);
    assert_eq!(value(&hall, MAP, "light", "hum"), ["absent", "7"]);
}

#[test]
fn a_mark_a_linked_copy_keeps_is_named() {
    let (hall, one, other) = linked(&[LABEL, PROTECTS]);
    let marked = |file: &str| value(&hall, file, "light", "_tb_protected_properties");
    warned(&hall, "set", &[MAP, LAMP, "light=450"]);
    let told = warned(&hall, "unprotect", &[MAP, LAMP, "light"]);
    assert!(
        told.contains(&format!("warning: {one} is an instance")),
        "{told}"
    );
    let commands = commands(&told);
    let step = commands.iter().find(|words| words[0] == "unprotect");
    let step = step.unwrap_or_else(|| panic!("{told}"));
    assert_eq!(step.len(), 4, "{told}");
    assert!(step[2].starts_with(other.trim_matches('\'')), "{told}");
    assert!(!told.contains(" own: "), "{told}");
    let save = commands.iter().find(|words| words[0] == "extract");
    for words in [step, save.expect("the save")] {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        warned(&hall, words[0], &words[1..]);
    }
    assert_eq!(marked(PREFAB), ["absent"]);
    assert_eq!(marked(MAP), ["absent"; 2]);
    assert_eq!(hall.alike(MAP), ["current"; 2]);
    assert_eq!(value(&hall, MAP, "light", "light"), ["450"; 2]);
}
