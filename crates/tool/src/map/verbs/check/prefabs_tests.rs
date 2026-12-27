//! `check` and `ls` over prefabs and their instances. `prefab::state_tests`
//! has the states themselves.
//!
//! See: context/lib/testing_guide.md

use super::finding::Rule;
use super::tests::{Bench, brushes, found, light, of, on_floor, point, sealed};
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::plain;

#[test]
fn check_leaves_a_turns_angle_alone() {
    let waypoint = |key| {
        point(
            "kinematic_waypoint",
            "32 32 32",
            &[("name", "a"), (key, "90")],
        )
    };
    let rules = |entity: String| -> Vec<Rule> {
        let found = found(&on_floor(&[entity]), &(vec![], sealed)).into_iter();
        // The compiler starts from no waypoint.
        found
            .map(|(rule, ..)| rule)
            .filter(|&rule| rule != Rule::LeaksUntested)
            .collect()
    };
    assert_eq!(rules(waypoint("angle")), []);
    for key in ["angles", "mangle"] {
        assert_eq!(rules(waypoint(key)), [Rule::UnknownKey], "{key}");
    }
    assert_eq!(
        rules(light("32 32 32", &[("angle", "90")])),
        [Rule::UnknownKey]
    );
    for key in ["angle", "angles", "mangle"] {
        let trigger = brushes(
            "trigger_volume",
            &[("target_tag", "a"), ("command", "enable"), (key, "90")],
            plain([0.0; 3], [32.0; 3]),
        );
        assert!(rules(trigger).contains(&Rule::UnknownKey), "{key}");
    }
}

/// A prefab of one lamp on a floor, with `keys` on the lamp.
fn lamp(keys: &[(&str, &str)]) -> String {
    on_floor(&[light("0 0 16", keys)])
}

#[test]
fn check_warns_of_what_place_refuses() {
    let protects = |keys| ("_tb_protected_properties", keys);
    let two = |second: &[(&str, &str)]| {
        let first = [("label", "bulb"), protects("light")];
        on_floor(&[light("0 0 16", &first), light("0 0 48", second)])
    };
    let locked = [("name", "shell"), ("locked", "1"), ("label", "x")];
    let region = brushes("map_region", &locked, plain([0.0; 3], [64.0; 3]));
    let cases = [
        (lamp(&[protects("light")]), 1, "no `label`"),
        (lamp(&[("label", " "), protects("light")]), 1, "no `label`"),
        (
            lamp(&[("label", "a"), protects("label")]),
            1,
            "protects `label`",
        ),
        (two(&[("label", "bulb")]), 1, "share the `label` `bulb`"),
        (two(&[("label", "other")]), 0, ""),
        (lamp(&[("label", "a"), protects("light")]), 0, ""),
        (lamp(&[]), 0, ""),
        (
            on_floor(&[super::tests::group("3", "prefab:door@a00000000", &[])]),
            1,
            "is a prefab instance",
        ),
        (on_floor(&[region]), 1, "is a locked region"),
    ];
    for (text, count, words) in cases {
        let bench = Bench::new(&on_floor(&[]));
        bench.write_prefab("lamp", &text);
        let checked = bench.check_folder("prefabs", &(vec![], sealed));
        assert_eq!(checked.code(), 0);
        let found: Vec<_> = of(checked)
            .into_iter()
            .filter(|(rule, ..)| *rule == Rule::UnusablePrefab)
            .collect();
        assert_eq!(found.len(), count, "{words}: {found:#?}");
        assert!(
            found.iter().all(|(_, _, message)| message.contains(words)),
            "{found:#?}"
        );
    }
}

#[test]
fn check_warns_of_a_prefab_no_verb_can_name() {
    let hall = Mod::new();
    hall.write("maps/hall.map", &textured(&on_floor(&[])));
    for (name, near) in [
        ("hall lamp", Some("hall_lamp")),
        ("lamp.v2", Some("lamp_v2")),
        ("lämp", Some("l_mp")),
        ("Unnamed", None),
        ("hall_lamp-2", None),
    ] {
        let file = format!("prefabs/{name}.prefab.map");
        hall.write(&file, &textured(&lamp(&[])));
        let place = ["maps/hall.map", name, "--at", "0,0,0", "--dry-run"];
        let named = hall.run("place", &place).code == 0;
        let (code, report) = hall.json("check", &[&file]);
        assert_eq!(code, 0, "{name}: {report}");
        let findings = report["findings"].as_array().expect("findings").iter();
        let found: Vec<&str> = findings
            .filter(|finding| finding["rule"] == "unusable-prefab")
            .map(|finding| finding["message"].as_str().expect("a message"))
            .collect();
        assert_eq!(found.len(), usize::from(!named), "{name}: {found:?}");
        for message in found {
            assert!(message.contains("Rename the file to one"), "{message}");
            assert!(message.contains("ASCII letters, digits"), "{message}");
            let such = near.map(|near| format!("such as `{near}.prefab.map`"));
            assert_eq!(message.contains("such as"), such.is_some(), "{message}");
            assert!(such.is_none_or(|such| message.contains(&such)), "{message}");
        }
    }
}

/// `text` in the texture [`Mod`] has.
fn textured(text: &str) -> String {
    text.replace(") wall ", ") test/grid64 ")
}

#[test]
fn check_asks_the_compiler_of_no_prefab() {
    let hall = Mod::new();
    hall.write("prefabs/lamp.prefab.map", &textured(&lamp(&[])));
    // No compiler is there to ask.
    let output = hall.run("check", &["prefabs/"]);
    assert_eq!(output.code, 0, "{}{}", output.stdout, output.stderr);
    assert!(
        output
            .stdout
            .contains("a prefab, which the compiler does not read")
    );
    assert!(
        !output.stdout.contains("leaks-untested"),
        "{}",
        output.stdout
    );

    // `--json` says what was not tested too.
    let (_, report) = hall.json("check", &["prefabs/"]);
    let not_tested = report["not_tested"].as_str().expect("words");
    assert!(not_tested.starts_with("what the compiler would find in a prefab"));
    assert!(output.stdout.contains(not_tested), "{}", output.stdout);

    hall.write(
        "prefabs/lamp.prefab.map",
        &textured(&lamp(&[])).replace("\"200\"", "\"bright\""),
    );
    assert_eq!(hall.run("check", &["prefabs/"]).code, 1);

    // A map beside it still needs one.
    hall.write("maps/hall.map", &textured(&on_floor(&[])));
    assert_eq!(hall.run("check", &["maps/hall.map"]).code, 2);
}

#[test]
fn ls_gives_what_place_takes() {
    let hall = Mod::new();
    let keys = [
        ("label", "bulb"),
        ("mangle", "30 -45 0"),
        ("_tb_protected_properties", "light;mangle;_color"),
    ];
    let spot = [&[("light", "300"), ("_falloff_range", "64")][..], &keys].concat();
    let text = on_floor(&[point("light_spot", "24 0 16", &spot)]);
    hall.write("prefabs/lamp.prefab.map", &text);
    let (code, listed) = hall.json("ls", &["prefabs/"]);
    assert_eq!(code, 0);
    let prefab = &listed["files"][0]["prefab"];
    assert_eq!(prefab["name"], "lamp");
    assert_eq!(
        prefab["parameters"],
        serde_json::json!(["bulb._color", "bulb.light=300", "bulb.mangle=30 -45 0"])
    );
    assert_eq!(
        prefab["bounds"],
        serde_json::json!({"min": [0, 0, -16], "max": [512, 512, 32]})
    );
    // As a shell takes it.
    let text = hall.run("ls", &["prefabs/"]).stdout;
    assert!(text.contains("'bulb.mangle=30 -45 0'"), "{text}");
}

#[test]
fn check_warns_once_a_link() {
    let hall = Mod::new();
    let instance = |id: &str, link: &str| {
        let keys = [("_tb_linked_group_id", link)];
        super::tests::group(id, "prefab:lamp@a00000000", &keys)
    };
    hall.write(
        "maps/hall.map",
        &on_floor(&[instance("2", "a"), instance("4", "a"), instance("6", "b")]),
    );
    let (_, report) = hall.json("check", &["maps/hall.map"]);
    let findings = report["findings"].as_array().expect("findings");
    let told: Vec<_> = findings
        .iter()
        .filter(|finding| finding["rule"] == "instance")
        .collect();
    let objects: Vec<_> = told
        .iter()
        .map(|finding| finding["objects"].clone())
        .collect();
    assert_eq!(
        objects,
        [
            serde_json::json!(["group#2", "group#4"]),
            serde_json::json!(["group#6"])
        ]
    );
    assert!(told.iter().all(|finding| finding["severity"] == "warning"));
}

#[test]
fn ls_reads_no_project_for_a_map_without_instances() {
    let hall = Mod::new();
    hall.write("postretro.toml", "not a manifest");
    hall.write("maps/hall.map", &on_floor(&[]));
    assert_eq!(hall.run("ls", &["maps/hall.map"]).code, 0);
}
