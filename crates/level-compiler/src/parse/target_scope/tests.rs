// How far a switch's `target_tag` reaches: what the build refuses, what it
// warns about, and what counts as a copy.
// See: context/lib/build_pipeline.md §Map groups, §Custom FGD

use postretro_level_format::trigger_volumes::TargetScope;

use crate::parse::map_text_test_fixtures::{MapText, assert_mentions, keys};

impl MapText {
    fn press(
        &mut self,
        classname: &str,
        name: &str,
        extra: &[(&str, &str)],
        group: &str,
    ) -> &mut Self {
        let mut authored = vec![("classname", classname), ("name", name)];
        authored.extend(extra);
        self.brush_entity(&keys(&authored, group), [0, 256, 0])
    }

    /// A switch for whatever is tagged `door`, scoped to its group or not.
    fn door_switch(&mut self, name: &str, scoped: bool, group: &str) -> &mut Self {
        let mut extra = vec![("target_tag", "door")];
        if scoped {
            extra.push(("target_scope", "group"));
        }
        self.press("switch", name, &extra, group)
    }

    /// A still mover tagged `door`.
    fn leaf(&mut self, group: &str) -> &mut Self {
        self.waypoint("shut", "open", [0, 0, 0], group)
            .waypoint("open", "", [0, 0, 64], group)
            .brush_entity(
                &keys(
                    &[
                        ("classname", "kinematic_mover"),
                        ("path", "shut"),
                        ("_tags", "door"),
                    ],
                    group,
                ),
                [0, 0, 0],
            )
    }

    /// A placed target of a switch, tagged `door`.
    fn placed(&mut self, classname: &str, extra: &[(&str, &str)], group: &str) -> &mut Self {
        let mut authored = vec![
            ("classname", classname),
            ("origin", "0 0 0"),
            ("_tags", "door"),
        ];
        authored.extend(extra);
        self.point_entity(&keys(&authored, group))
    }

    #[track_caller]
    fn assert_quiet(&self, case: &str) {
        let (_, warnings) = self.parse_with_warnings();
        assert_eq!(warnings, Vec::<String>::new(), "{case}");
    }

    /// The one warning, that a switch without the key reaches a copy.
    #[track_caller]
    fn assert_forgotten_key(&self, case: &str, parts: &[&str]) {
        let (_, warnings) = self.parse_with_warnings();
        assert_eq!(warnings.len(), 1, "{case}: {warnings:?}");
        assert_mentions(&warnings[0], &["`target_tag` `door`", "in its copy"]);
        assert_mentions(&warnings[0], parts);
    }
}

#[test]
fn the_key_reads_group_or_nothing() {
    for classname in ["switch", "trigger_volume"] {
        for (value, scope) in [("group", TargetScope::Group), ("", TargetScope::Map)] {
            let mut map = MapText::new();
            map.group("1", "vault", "").leaf("1").press(
                classname,
                "button",
                &[("target_tag", "door"), ("target_scope", value)],
                "1",
            );
            let (parsed, warnings) = map.parse_with_warnings();
            assert_eq!(parsed.trigger_volumes[0].target_scope, scope);
            assert_eq!(warnings, Vec::<String>::new());
        }
        for (extra, complaint) in [
            (
                [("target_tag", "door"), ("target_scope", "map")],
                "unknown `target_scope` `map`",
            ),
            (
                [("on_fire", "open"), ("target_scope", "group")],
                "no `target_tag`",
            ),
        ] {
            let mut map = MapText::new();
            map.group("1", "vault", "")
                .leaf("1")
                .press(classname, "button", &extra, "1");
            assert_mentions(&map.error(), &[classname, "`button`", complaint]);
        }
    }
}

#[test]
fn a_scoped_switch_builds_with_any_kind_of_target_in_or_under_its_group() {
    for (classname, extra) in [
        ("projectile_trap", &[("weapon", "dart")][..]),
        ("entity_spawner", &[("archetype", "grunt"), ("count", "1")]),
        ("item_spawn", &[("item", "medkit")]),
        ("ai_attack_pool", &[("member_tag", "guard")]),
    ] {
        for holder in ["1", "2"] {
            let mut map = MapText::new();
            map.group("1", "vault", "")
                .group("2", "inner", "1")
                .door_switch("button", true, "1")
                .placed(classname, extra, holder);
            map.assert_quiet(classname);
        }
    }
    let mut double_door = MapText::new();
    double_door
        .group("1", "vault", "")
        .group("2", "left", "1")
        .group("3", "right", "1")
        .door_switch("button", true, "1")
        .leaf("2")
        .leaf("3");
    double_door.assert_quiet("a double door");
}

// The room holds a door, but the switch promised one in its own group. What no
// command can drive is no target, whatever its tags.
#[test]
fn a_scoped_switch_with_no_target_in_its_own_group_fails() {
    let mut map = MapText::new();
    map.group("1", "room", "")
        .group("2", "panel", "1")
        .leaf("1")
        .placed("billboard_emitter", &[], "2")
        .door_switch("button", true, "2");
    assert_mentions(&map.error(), &["`button`", "`panel`", "tagged `door`"]);
}

#[test]
fn each_door_of_a_room_needs_its_own_target() {
    for (blast_door_has_a_leaf, linked) in
        [(true, false), (true, true), (false, false), (false, true)]
    {
        let mut map = MapText::new();
        map.group("9", "room", "");
        let names: [&str; 3] = if linked {
            ["door"; 3]
        } else {
            ["blast_door", "airlock", "hatch"]
        };
        for (id, name) in ["1", "2", "3"].into_iter().zip(names) {
            let link = if linked { "{abc}" } else { "" };
            map.container(
                "_tb_group",
                id,
                name,
                &[("_tb_group", "9"), ("_tb_linked_group_id", link)],
            )
            .door_switch(&format!("button_{id}"), true, id);
            if id != "1" || blast_door_has_a_leaf {
                map.leaf(id);
            }
        }
        if blast_door_has_a_leaf {
            map.assert_quiet("every door whole");
        } else {
            assert_mentions(&map.error(), &["`button_1`", names[0]]);
        }
    }
}

// A prefab file opened alone has no group around its contents.
#[test]
fn an_ungrouped_scoped_switch_warns_and_reaches_the_map() {
    let mut map = MapText::new();
    map.leaf("").door_switch("button", true, "");
    let (parsed, warnings) = map.parse_with_warnings();
    assert_eq!(parsed.trigger_volumes[0].target_scope, TargetScope::Map);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_mentions(&warnings[0], &["`button`", "in no group", "whole map"]);
}

#[test]
fn a_copied_switch_without_the_key_warns_until_it_leaves_its_group() {
    let room = |switch_in: &str, copies: &[&str]| {
        let mut map = MapText::new();
        for copy in copies {
            map.group(copy, "vault", "").leaf(copy);
        }
        map.door_switch("button", false, switch_in);
        map
    };
    room("1", &["1", "2"]).assert_forgotten_key("a copy", &["`button`", "`vault`", "id `2`"]);
    room("", &["1", "2"]).assert_quiet("moved out of the group");
    room("1", &["1"]).assert_quiet("no copy");
}

// The panel holds the switch, its room holds the door, and the room is copied.
#[test]
fn a_copied_room_warns_for_a_switch_in_an_inner_group() {
    let mut map = MapText::new();
    for (room, panel) in [("1", "3"), ("2", "4")] {
        map.group(room, "room", "")
            .group(panel, "panel", room)
            .leaf(room);
    }
    map.door_switch("button", false, "3");
    map.assert_forgotten_key("an inner group", &["`room`", "id `1`", "id `2`"]);
}

#[test]
fn a_shared_name_or_link_id_makes_a_copy_and_a_stock_name_does_not() {
    let pair = |first: (&str, &str), second: (&str, &str)| {
        let mut map = MapText::new();
        for (id, (name, link)) in [("1", first), ("2", second)] {
            map.container("_tb_group", id, name, &[("_tb_linked_group_id", link)])
                .leaf(id);
        }
        map.door_switch("button", false, "1");
        map
    };
    for (first, second) in [
        (
            ("prefab:vault@a1b2c3d4e", ""),
            ("prefab:vault@f0f0f0f0f", ""),
        ),
        (("Unnamed", "{abc}"), ("Unnamed", "{abc}")),
        (("vault", "{abc}"), ("strongroom", "{abc}")),
    ] {
        pair(first, second).assert_forgotten_key(first.0, &["`button`"]);
    }
    for (first, second) in [
        (("Unnamed", "{abc}"), ("Unnamed", "{def}")),
        (("", "{abc}"), ("", "{def}")),
    ] {
        pair(first, second).assert_quiet(first.0);
    }

    let mut nested = MapText::new();
    nested
        .group("1", "vault", "")
        .group("2", "vault", "1")
        .leaf("1")
        .leaf("2")
        .door_switch("button", false, "2");
    nested.assert_quiet("an inner group named like the one around it");
}

// `member_tag` would still enrol every copy's enemies, so pools stay one per tag.
#[test]
fn two_copies_of_an_attack_pool_still_fail() {
    let mut map = MapText::new();
    for copy in ["1", "2"] {
        map.group(copy, "arena", "")
            .placed("ai_attack_pool", &[("member_tag", "guard")], copy)
            .door_switch("button", true, copy);
    }
    assert_mentions(&map.error(), &["ai_attack_pool", "`door`"]);
}
