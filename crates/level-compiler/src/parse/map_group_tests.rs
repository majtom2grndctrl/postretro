// Names stated in map groups: each copy of a group finds its own members.
// See: context/lib/build_pipeline.md §Map groups

use super::map_text_test_fixtures::{
    MapText, assert_mentions, height_in_map_units, origin, path, paths, three_sliding_doors,
};
use super::tests::parse_inline_map;
use crate::map_data::{MapData, NavParams};
use crate::navmesh_bake::mover_poses::nav_poses;

/// Two copies of a mover with two waypoints; the second opens twice as high.
#[test]
fn each_copy_of_a_mover_travels_its_own_waypoints() {
    let mut map = MapText::new();
    for (copy, open) in [("1", 64), ("2", 128)] {
        map.group(copy, "door", "")
            .waypoint("closed", "open", [0, 0, 0], copy)
            .waypoint("open", "", [0, 0, open], copy)
            .mover("door", "closed", [0, 0, 0], copy);
    }
    let parsed = map.parse().expect("two copies of a door must parse");
    let paths: Vec<_> = parsed.kinematic_movers.iter().map(path).collect();
    assert_eq!(
        paths,
        [
            vec![("closed", 0), ("open", 64)],
            vec![("closed", 0), ("open", 128)]
        ]
    );
}

/// Three door groups, plain and linked: each door keeps its own nodes, and
/// each light rides its own door.
#[test]
fn each_copy_of_a_door_keeps_its_nodes_and_its_light() {
    for linked in [false, true] {
        let mut map = MapText::new();
        for (copy, open) in [("1", 64), ("2", 96), ("3", 128)] {
            let link = if linked { "{abc}" } else { "" };
            map.container(
                "_tb_group",
                copy,
                "blast_door",
                &[("_tb_linked_group_id", link)],
            )
            .door(copy, open);
        }
        let (map, warnings) = map.parse_with_warnings();
        assert_eq!(
            paths(&map),
            [64, 96, 128].map(|open| vec![("closed", 0), ("open", open)])
        );
        let riders: Vec<(usize, u32)> = map
            .carried_light_links
            .iter()
            .map(|link| (link.source_light_index, link.mover_id))
            .collect();
        assert_eq!(riders, [(0, 0), (1, 1), (2, 2)]);
        assert_eq!(warnings, [""; 0], "linked: {linked}");
    }
}

#[test]
fn an_ungrouped_lift_keeps_its_path_beside_a_group_with_the_same_names() {
    let mut map = MapText::new();
    map.group("1", "door", "")
        .door("1", 64)
        .waypoint("closed", "open", [0, 0, 8], "")
        .waypoint("open", "", [0, 0, 200], "")
        .mover("lift", "closed", [0, 0, 0], "");
    let map = map.parse().unwrap();
    assert_eq!(paths(&map)[1], [("closed", 8), ("open", 200)]);
}

#[test]
fn a_mover_beside_its_waypoints_nested_group_binds_to_them_in_each_copy() {
    let mut map = MapText::new();
    for (door, track, open) in [("1", "2", 64), ("3", "4", 128)] {
        map.group(door, "door", "")
            .group(track, "track", door)
            .waypoint("closed", "open", [0, 0, 0], track)
            .waypoint("open", "", [0, 0, open], track)
            .mover("door", "closed", [0, 0, 0], door);
    }
    let (map, warnings) = map.parse_with_warnings();
    assert_eq!(
        paths(&map),
        [64, 128].map(|open| vec![("closed", 0), ("open", open)])
    );
    assert_eq!(warnings, [""; 0]);
}

#[test]
fn a_door_in_a_room_takes_its_own_waypoint_and_the_rooms_lift_takes_the_rooms() {
    let mut map = MapText::new();
    map.group("1", "room", "")
        .group("2", "door", "1")
        .door("2", 64)
        .waypoint("low", "open", [0, 0, 8], "1")
        .waypoint("open", "", [0, 0, 200], "1")
        .mover("lift", "low", [0, 0, 0], "1");
    let map = map.parse().unwrap();
    assert_eq!(
        paths(&map),
        [
            vec![("closed", 0), ("open", 64)],
            vec![("low", 8), ("open", 200)]
        ]
    );
}

#[test]
fn a_grouped_waypoint_may_lead_to_an_ungrouped_one() {
    let mut map = MapText::new();
    map.group("1", "crusher", "")
        .waypoint("up", "down", [0, 0, 64], "1")
        .mover("crusher", "up", [0, 0, 64], "1")
        .waypoint("down", "", [0, 0, 0], "");
    let (map, warnings) = map.parse_with_warnings();
    assert_eq!(paths(&map), [[("up", 64), ("down", 0)]]);
    assert_eq!(warnings, [""; 0]);
}

/// `next` is looked up from the waypoint that states it, not from the mover:
/// from an ungrouped lift, the two groups' `open` are equally close.
#[test]
fn a_path_that_enters_a_group_stays_in_it() {
    let mut map = MapText::new();
    map.group("1", "a", "")
        .group("2", "b", "")
        .waypoint("open", "", [0, 0, 64], "1")
        .waypoint("entry", "open", [0, 0, 8], "2")
        .waypoint("open", "", [0, 0, 128], "2")
        .mover("lift", "entry", [0, 0, 0], "")
        .waypoint("closed", "open", [0, 0, 0], "1")
        .mover("door", "closed", [0, 0, 0], "1");
    let (map, warnings) = map.parse_with_warnings();
    assert_eq!(paths(&map)[0], [("entry", 8), ("open", 128)]);
    assert_eq!(warnings, [""; 0]);
}

#[test]
fn layers_do_not_scope_names() {
    let mut map = MapText::new();
    for (layer, open) in [("1", 64), ("2", 128)] {
        map.container("_tb_layer", layer, "west", &[]);
        for (name, next, z) in [("closed", "open", 0), ("open", "", open)] {
            map.point_entity(&[
                ("classname", "kinematic_waypoint"),
                ("name", name),
                ("next", next),
                ("origin", &origin([0, 0, z])),
                ("_tb_layer", layer),
            ]);
        }
        map.brush_entity(
            &[
                ("classname", "kinematic_mover"),
                ("name", "door"),
                ("path", "closed"),
                ("_tb_layer", layer),
            ],
            [0, 0, 0],
        );
    }
    assert_mentions(&map.error(), &["ambiguous", "`closed`", "in no group"]);
}

#[test]
fn a_repeated_waypoint_name_fails_only_when_something_refers_to_it() {
    let mut map = MapText::new();
    map.waypoint("spare", "", [0, 0, 8], "")
        .waypoint("spare", "", [0, 0, 16], "")
        .waypoint("closed", "open", [0, 0, 0], "")
        .waypoint("open", "", [0, 0, 64], "")
        .mover("door", "closed", [0, 0, 0], "");
    let (_, warnings) = map.parse_with_warnings();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert_mentions(&warnings[0], &["`spare`", "\"0 0 8\"", "not reached"]);
    assert_mentions(&warnings[1], &["`spare`", "\"0 0 16\"", "not reached"]);

    map.mover("lift", "spare", [0, 0, 0], "");
    assert_mentions(
        &map.error(),
        &["`lift`", "`spare`", "\"0 0 8\"", "\"0 0 16\""],
    );
}

#[test]
fn a_repeated_destination_name_fails_only_when_something_refers_to_it() {
    let link = [("landmark", "spot"), ("target", "far")];
    let seam = [("name", "gate"), ("target", "next"), ("landmark", "spot")];
    let referrers: [(&str, &[(&str, &str)]); 3] = [
        ("trigger_teleport", &[("target", "spot")]),
        ("ghost_link", &link),
        ("level_seam", &seam),
    ];
    let two = |map: &mut MapText| {
        map.destination("spot", 8, "")
            .destination("spot", 16, "")
            .destination("far", 256, "");
    };
    let mut unused = MapText::new();
    two(&mut unused);
    unused.parse().expect("nothing refers to them");
    for (classname, extra) in referrers {
        let mut map = MapText::new();
        two(&mut map);
        map.region(classname, extra, "");
        assert_mentions(
            &map.error(),
            &[classname, "`spot`", "entity 1 ", "entity 2 "],
        );
    }
}

#[test]
fn a_copy_that_lost_a_waypoint_warns_when_one_other_copy_has_it() {
    let mut map = MapText::new();
    map.group("1", "blast_door", "")
        .door("1", 64)
        .group("2", "blast_door", "")
        .waypoint("closed", "open", [0, 0, 0], "2")
        .mover("door", "closed", [0, 0, 0], "2");
    let (parsed, warnings) = map.parse_with_warnings();
    assert_eq!(paths(&parsed)[1], [("closed", 0), ("open", 64)]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_mentions(&warnings[0], &["`open`", "(id `1`)", "(id `2`)"]);

    map.group("3", "blast_door", "").door("3", 128);
    assert_mentions(&map.error(), &["ambiguous", "(id `1`)", "(id `3`)"]);
}

// The ungrouped waypoint is in no copy, so only the mover's own group shows that
// the path crossed.
#[test]
fn a_path_through_an_ungrouped_waypoint_into_another_copy_warns_once() {
    let mut map = MapText::new();
    map.waypoint("start", "open", [0, 0, 0], "")
        .group("1", "door", "")
        .mover("door", "start", [0, 0, 0], "1")
        .group("2", "door", "")
        .mover("door", "start", [0, 0, 0], "2")
        .waypoint("open", "end", [0, 0, 64], "2")
        .waypoint("end", "", [0, 0, 96], "2");
    let (parsed, warnings) = map.parse_with_warnings();
    assert_eq!(paths(&parsed)[0], paths(&parsed)[1]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_mentions(&warnings[0], &["`open`", "(id `1`)", "(id `2`)"]);
}

// The first crossing must not hide a second one inside the copy it led to.
#[test]
fn a_path_warns_for_each_copy_it_crosses_into() {
    let mut map = MapText::new();
    map.group("1", "room", "")
        .mover("door", "start", [0, 0, 0], "1")
        .group("2", "room", "")
        .waypoint("start", "open", [0, 0, 0], "3")
        .group("3", "door", "2")
        .group("4", "door", "2")
        .waypoint("open", "", [0, 0, 64], "4");
    let (_, warnings) = map.parse_with_warnings();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert_mentions(&warnings[0], &["`start`", "(id `1`)", "(id `2`)"]);
    assert_mentions(&warnings[1], &["`open`", "(id `3`)", "(id `4`)"]);
}

#[test]
fn a_broken_path_names_the_group_of_its_mover() {
    let mut map = MapText::new();
    map.group("1", "door", "")
        .door("1", 64)
        .group("2", "door", "");
    map.waypoint("closed", "gone", [0, 0, 0], "2")
        .mover("door", "closed", [0, 0, 0], "2");
    assert_mentions(&map.error(), &["`gone`", "(id `2`)"]);
}

#[test]
fn a_waypoint_lost_from_a_room_names_both_rooms_from_a_door_inside_one() {
    let mut map = MapText::new();
    for (room, door, whole) in [("1", "2", true), ("3", "4", false)] {
        map.group(room, "room", "")
            .group(door, "door", room)
            .waypoint("closed", "open", [0, 0, 0], door)
            .mover("door", "closed", [0, 0, 0], door);
        if whole {
            map.waypoint("open", "", [0, 0, 64], room);
        }
    }
    let (_, warnings) = map.parse_with_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_mentions(&warnings[0], &["`open`", "(id `1`)", "(id `3`)"]);
}

#[test]
fn a_light_whose_door_is_gone_rides_the_other_copys_and_warns() {
    let mut map = MapText::new();
    map.group("1", "blast_door", "")
        .door("1", 64)
        .group("2", "blast_door", "")
        .light(&[("carrier", "door")], 8, "2");
    let (map, warnings) = map.parse_with_warnings();
    assert_eq!(map.carried_light_links.len(), 2);
    assert_eq!(map.carried_light_links[1].mover_id, 0);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_mentions(&warnings[0], &["`door`", "(id `1`)", "(id `2`)"]);
}

#[test]
fn a_waypoint_no_mover_reaches_warns_though_another_copys_is_reached() {
    let mut map = MapText::new();
    map.group("1", "blast_door", "")
        .door("1", 64)
        .group("2", "blast_door", "")
        .waypoint("closed", "", [0, 0, 0], "2");
    let (_, warnings) = map.parse_with_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_mentions(&warnings[0], &["`closed`", "(id `2`)", "not reached"]);
}

#[test]
fn a_path_through_two_waypoints_of_one_name_fails() {
    let mut map = MapText::new();
    map.group("1", "door", "")
        .waypoint("stop", "out", [0, 0, 0], "1")
        .waypoint("out", "stop", [0, 0, 64], "")
        .waypoint("stop", "", [0, 0, 128], "")
        .mover("door", "stop", [0, 0, 0], "1");
    assert_mentions(
        &map.error(),
        &["two waypoints named `stop`", "(id `1`)", "in no group"],
    );
}

/// The heights a map's teleporters send to and stand at, in map units.
fn teleporter_heights(map: &MapData) -> Vec<(i32, i32)> {
    map.teleporters
        .teleporters
        .iter()
        .map(|teleporter| {
            (
                height_in_map_units(f64::from(teleporter.destination_origin[1])),
                height_in_map_units(f64::from(teleporter.landmark_origin[1])),
            )
        })
        .collect()
}

#[test]
fn teleporters_ghost_links_and_seams_find_their_own_groups_destinations() {
    let mut map = MapText::new();
    for (group, seam, near, far) in [("1", "west", 8, 64), ("2", "east", 16, 128)] {
        map.group(group, "hall", "")
            .destination("near", near, group)
            .destination("far", far, group)
            .region(
                "trigger_teleport",
                &[
                    ("mode", "seamless"),
                    ("target", "far"),
                    ("landmark", "near"),
                ],
                group,
            )
            .region(
                "ghost_link",
                &[("target", "far"), ("landmark", "near")],
                group,
            )
            .region(
                "level_seam",
                &[("name", seam), ("target", "next"), ("landmark", "near")],
                group,
            );
    }
    let (map, warnings) = map.parse_with_warnings();
    assert_eq!(teleporter_heights(&map), [(64, 8), (128, 16)]);
    let height = |origin: [f32; 3]| height_in_map_units(f64::from(origin[1]));
    let links: Vec<(i32, i32)> = map
        .ghost_links
        .links
        .iter()
        .map(|link| (height(link.target_origin), height(link.landmark_origin)))
        .collect();
    assert_eq!(links, [(64, 8), (128, 16)]);
    let seams: Vec<i32> = map
        .seams
        .seams
        .iter()
        .map(|seam| height(seam.landmark_origin))
        .collect();
    assert_eq!(seams, [8, 16]);
    assert_eq!(warnings, [""; 0]);
}

#[test]
fn a_teleporter_may_target_another_copy_of_its_room() {
    let mut map = MapText::new();
    map.group("1", "room", "")
        .region("trigger_teleport", &[("target", "arrival")], "1")
        .group("2", "room", "")
        .destination("arrival", 64, "2");
    let (map, warnings) = map.parse_with_warnings();
    assert_eq!(teleporter_heights(&map)[0].0, 64);
    assert_eq!(warnings, [""; 0]);
}

#[test]
fn a_landmark_in_another_copy_fails_and_names_both() {
    let referrers: [(&str, &[(&str, &str)]); 3] = [
        (
            "trigger_teleport",
            &[
                ("mode", "seamless"),
                ("target", "far"),
                ("landmark", "near"),
            ],
        ),
        ("ghost_link", &[("target", "far"), ("landmark", "near")]),
        ("level_seam", &[("target", "next"), ("landmark", "near")]),
    ];
    // The referrer directly in the room, then in a group inside it.
    for inner in [false, true] {
        for (classname, extra) in referrers {
            let mut map = MapText::new();
            map.destination("far", 64, "");
            for (room, nested, whole) in [("1", "2", true), ("3", "4", false)] {
                map.group(room, "room", "").group(nested, "gate", room);
                let mut extra = extra.to_vec();
                extra.push(("name", room));
                map.region(classname, &extra, if inner { nested } else { room });
                if whole {
                    map.destination("near", 8, room);
                }
            }
            let error = map.error();
            assert_mentions(&error, &["landmark", "`near`", "(id `1`)", "(id `3`)"]);
        }
    }
}

#[test]
fn a_seam_name_stays_unique_across_groups() {
    let mut map = MapText::new();
    for group in ["1", "2"] {
        map.group(group, "hall", "").region(
            "level_seam",
            &[("name", "gate"), ("target", "next")],
            group,
        );
    }
    assert_mentions(&map.error(), &["duplicate seam name `gate`"]);
}

/// A group whose id repeats holds nothing the compiler can name, so its
/// contents are ungrouped.
#[test]
fn contents_of_a_group_with_a_repeated_id_count_as_ungrouped() {
    let mut map = MapText::new();
    map.group("1", "a", "")
        .group("1", "b", "")
        .waypoint("closed", "", [0, 0, 0], "1")
        .waypoint("closed", "", [0, 0, 8], "")
        .mover("door", "closed", [0, 0, 0], "");
    assert_mentions(&map.error(), &["ambiguous", "in no group"]);
}

/// Names were map-wide before groups scoped them, and every shipped map still
/// means what it meant: its paths follow the same waypoints.
#[test]
fn every_dev_map_resolves_its_paths_as_a_map_wide_lookup_does() {
    let maps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/maps");
    let mut movers_checked = 0;
    for file in std::fs::read_dir(maps).unwrap() {
        let file = file.unwrap().path();
        if file.extension().is_none_or(|extension| extension != "map") {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        if !text.contains("kinematic_mover") {
            continue;
        }
        let parsed = parse_inline_map(&movers_and_groups(&text))
            .unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        let expected = map_wide_paths(&text);
        let actual: Vec<Vec<&str>> = parsed
            .kinematic_movers
            .iter()
            .map(|mover| mover.nodes.iter().map(|node| node.name.as_str()).collect())
            .collect();
        assert_eq!(actual, expected, "{}", file.display());
        movers_checked += actual.len();
    }
    assert!(movers_checked > 0, "no dev map holds a mover");
}

/// A map cut down to what its paths depend on: every mover, waypoint and group
/// marker, and one world brush. The rest of a large map takes minutes to read.
fn movers_and_groups(text: &str) -> String {
    let mut kept = String::new();
    for entity in text.split("\n{\n\"classname\" ").skip(1) {
        let brushes_kept = match entity.split('"').nth(1).unwrap() {
            "kinematic_mover" | "kinematic_waypoint" => usize::MAX,
            "worldspawn" => 1,
            "func_group" => 0,
            _ => continue,
        };
        let mut blocks = entity.split("\n{\n");
        let keys = blocks.next().unwrap().trim_end_matches("\n}");
        kept.push_str("{\n\"classname\" ");
        kept.push_str(keys.split("\n}\n").next().unwrap());
        for brush in blocks.take(brushes_kept) {
            let faces = brush.split("\n}").next().unwrap();
            kept.push_str(&format!("\n{{\n{faces}\n}}"));
        }
        kept.push_str("\n}\n");
    }
    kept
}

/// Each mover's path from one map-wide name table, read off the map text. No
/// dev map repeats a waypoint name, so a name says which waypoint it is.
fn map_wide_paths(text: &str) -> Vec<Vec<String>> {
    let mut nexts = std::collections::HashMap::new();
    let mut starts = Vec::new();
    for entity in text.split("\n{\n\"classname\" \"").skip(1) {
        let value = |key: &str| {
            entity
                .lines()
                .take_while(|line| *line != "}")
                .find_map(|line| line.strip_prefix(&format!("\"{key}\" \"")))
                .map(|value| value.trim_end_matches('"').to_owned())
                .unwrap_or_default()
        };
        if entity.starts_with("kinematic_mover\"") {
            starts.push(value("path"));
        } else if entity.starts_with("kinematic_waypoint\"") {
            let repeated = nexts.insert(value("name"), value("next"));
            assert_eq!(repeated, None, "a repeated waypoint name");
        }
    }
    starts
        .into_iter()
        .map(|start| {
            let mut path = vec![start];
            while let Some(next) = nexts.get(path.last().unwrap()).filter(|n| !n.is_empty()) {
                path.push(next.clone());
            }
            path
        })
        .collect()
}

/// The mover light gate has the same test beside its own poses.
#[test]
fn copies_of_a_door_are_posed_for_navigation_along_their_own_nodes() {
    let (map, opens) = three_sliding_doors();
    let poses = nav_poses(&map.kinematic_movers, &NavParams::default());
    let docks: Vec<_> = poses.chunks(2).collect();
    assert_eq!(docks.len(), 3);
    for (copy, (dock, expected)) in docks.iter().zip(opens).enumerate() {
        let slid = dock[1].bounds.min - dock[0].bounds.min;
        assert!((slid - expected).length() < 1.0e-6, "copy {copy}: {slid}");
    }
}
