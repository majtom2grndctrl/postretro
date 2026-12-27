//! What an edit inside a prefab instance warns of.
//!
//! See: context/lib/testing_guide.md

use crate::map::prefab::test_mod::Mod;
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
    let file = "prefabs/lamp.prefab.map does not hold this edit";
    let hall1 = hall(&[LABEL]);
    let told = warned(&hall1, "push", &[MAP, SHELF_TOP, "8"]);
    assert!(told.contains(file), "{told}");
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
