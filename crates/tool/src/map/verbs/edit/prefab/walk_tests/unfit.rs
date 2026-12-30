//! Everything no prefab may hold, by its [`Unfit`]: in a prefab's file, where
//! `place` refuses it and `update-prefabs` and `check` leave its instances,
//! and in the group `extract` would make a prefab of.
//!
//! See: context/lib/testing_guide.md

use super::super::extract_tests::{PLAIN, pillar};
use super::super::place_tests::{LAMP, MAP, done, hall, lamp};
use super::super::update_tests::place;
use super::*;
use crate::map::prefab::Unfit;
use crate::map::test_maps::{entity, plain};

const PLACE: [&str; 5] = ["place", MAP, "lamp", "--at", "0,0,0"];
const PROTECTS: &str = "\"_tb_protected_properties\" \"light\"\n";
const LABEL: &str = "\"label\" \"bulb\"\n";

/// One thing a file may hold.
struct Cause {
    name: &'static str,
    /// Puts it in a map, in the group given, or beside the lamp there.
    spoil: fn(&str, Option<&str>) -> String,
    way: Option<fn() -> Way>,
}

/// A group `id` in the group `around`.
fn group(name: &str, id: &str, more: &[(&str, &str)], around: Option<&str>) -> String {
    let keys = [
        ("classname", "func_group"),
        ("_tb_type", "_tb_group"),
        ("_tb_name", name),
        ("_tb_id", id),
    ];
    let around = around.map(|around| ("_tb_group", around));
    entity(7, &[&keys[..], more, around.as_slice()].concat(), &[])
}

/// A light that has the lamp's label and protects a key as that does.
fn twin(origin: &str, around: Option<&str>) -> String {
    let light = [
        ("classname", "light"),
        ("origin", origin),
        ("light", "300"),
        ("_falloff_range", "64"),
        ("label", "bulb"),
        ("_tb_protected_properties", "light"),
    ];
    let around = around.map(|around| ("_tb_group", around));
    entity(8, &[&light[..], around.as_slice()].concat(), &[])
}

fn causes(unfit: &Unfit) -> Vec<Cause> {
    let one = |name, spoil, way| vec![Cause { name, spoil, way }];
    match unfit {
        Unfit::ProtectsLabel { .. } => one(
            "it protects its label",
            |text, _| text.replace(PROTECTS, &PROTECTS.replace("light", "light;label")),
            Some(|| way(&["unprotect"])),
        ),
        Unfit::NoLabel { .. } => one(
            "it has no label",
            |text, _| text.replace(LABEL, ""),
            Some(|| way(&["set"]).gap("<name>", "bulb")),
        ),
        Unfit::SharedLabel { .. } => vec![
            Cause {
                name: "another has its label",
                spoil: |text, around| text.to_string() + &twin("0 32 16", around),
                way: Some(|| {
                    let named = way(&["set"]).gap("<name>", "glow");
                    named.gap("<one of them>", "light@0,32,16")
                }),
            },
            Cause {
                name: "two in linked groups have one label",
                spoil: |text, around| {
                    let text = text.replace(LABEL, "\"label\" \"own\"\n");
                    let moved = ("_tb_transformation", "1 0 0 0 0 1 0 64 0 0 1 0 0 0 0 1");
                    let link = ("_tb_linked_group_id", "posts");
                    let posts = [
                        group("post", "8", &[link], around),
                        twin("0 32 16", Some("8")),
                        group("post", "9", &[link, moved], around),
                        twin("0 96 16", Some("9")),
                    ];
                    text + &posts.concat()
                },
                way: Some(|| {
                    let named = way(&["unlink", "set"]).gap("<name>", "glow");
                    named.gap("<one of them>", "light@0,32,16")
                }),
            },
        ],
        Unfit::HoldsInstance { .. } => one(
            "an instance in it",
            |text, around| {
                let light = twin("0 32 16", Some("8")).replace(LABEL, "\"label\" \"glow\"\n");
                text.to_string() + &group("prefab:door", "8", &[], around) + &light
            },
            Some(|| way(&["ungroup"])),
        ),
        Unfit::HoldsLocked { .. } => one(
            "a locked region",
            |text, around| {
                let around = around.map(|around| ("_tb_group", around));
                let region = [("classname", "map_region"), ("locked", "1")];
                let keys = [&region[..], around.as_slice()].concat();
                let solid = plain([512.0; 3], [576.0; 3]);
                text.to_string() + &entity(8, &keys, &[solid])
            },
            None,
        ),
    }
}

#[test]
fn everything_no_prefab_may_hold_is_named_with_its_way_out() {
    for unfit in Unfit::each(FIELD) {
        for Cause { name, spoil, way } in causes(&unfit) {
            let ways = |looks: bool| -> Vec<Way> {
                let way = way.map(|way| way());
                let looked = way.map(|mut way| {
                    way.runs.extend(looks.then_some("check"));
                    way
                });
                looked.into_iter().collect()
            };
            let broken = move || {
                let hall = hall("valve");
                hall.write(LAMP, &spoil(&lamp(), None));
                hall
            };
            let reason = unfit.to_string();
            walk(name, broken, refuses(&PLACE), ways(true)).take(&reason);

            let stands = move || {
                let hall = hall("valve");
                place(&hall, &PLACE[2..]);
                hall.write(LAMP, &spoil(&lamp(), None));
                hall
            };
            walk(name, stands, leaves(&["lamp", MAP]), ways(true)).take(&reason);
            // `check` says it of the instance, and of the file.
            let of_file = stands().run("check", &[LAMP]).stdout;
            for told in [&found(&stands())[0], &of_file] {
                assert!(
                    reason.split(FIELD).all(|words| told.contains(words)),
                    "{told}"
                );
            }

            let grouped = move || {
                let hall = pillar("valve");
                done(&hall, "protect", &[MAP, "group#1/label:bulb", "light"]);
                hall.write(MAP, &spoil(&hall.read(MAP), Some("1")));
                hall
            };
            let first = refuses(&[&["extract"][..], &PLAIN].concat());
            let made = ways(false).into_iter().map(|way| {
                way.asked(|hall| assert!(hall.alike(MAP).contains(&"current".to_string())))
            });
            walk(name, grouped, first, made.collect()).take(&reason);
        }
    }
}

/// A prefab with two such things: the message names the first, and `check`
/// lists both.
pub(super) fn held_back() -> Vec<Walk> {
    let broken = || {
        let hall = hall("valve");
        let mut text = lamp();
        for unfit in Unfit::each(FIELD) {
            if matches!(
                unfit,
                Unfit::ProtectsLabel { .. } | Unfit::HoldsInstance { .. }
            ) {
                text = (causes(&unfit)[0].spoil)(&text, None);
            }
        }
        hall.write(LAMP, &text);
        hall
    };
    let both = way(&["unprotect", "check"]).done().asked(move |hall| {
        let listed = commands(&broken().run("check", &[LAMP]).stdout);
        let listed: Vec<_> = listed.into_iter().filter(|words| printed(words)).collect();
        let verbs: Vec<&str> = listed.iter().map(|words| words[0].as_str()).collect();
        assert_eq!(verbs, ["unprotect", "ungroup"]);
        run(hall, &here(&listed[1]));
        place(hall, &PLACE[2..]);
        assert_eq!(hall.alike(MAP), ["current"]);
    });
    vec![walk("two at once", broken, refuses(&PLACE), vec![both])]
}
