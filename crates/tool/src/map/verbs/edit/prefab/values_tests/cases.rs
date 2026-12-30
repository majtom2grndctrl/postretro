//! A prefab for each kind of reference, and a protected value that changes
//! what it reaches.
//!
//! See: context/lib/testing_guide.md

use super::{SCOPED, door, doors, part, path, protects, switch};
use crate::map::verbs::edit::refs_scope_tests::Keys;

/// What a refusal offers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Ways {
    /// Give the value beside it, or both sides a new one.
    Either,
    /// Only both sides.
    Both,
    /// Only the value.
    Keep,
}

pub(super) struct Case {
    pub(super) name: &'static str,
    pub(super) prefab: Vec<String>,
    /// The protected value, as `place` takes it.
    pub(super) bad: &'static str,
    /// The reference it changes, as the refusal states it.
    pub(super) cut: &'static str,
    pub(super) ways: Ways,
}

pub(super) fn cases() -> Vec<Case> {
    let tags = |tags: &'static str| [("_tags", tags), protects("_tags")];
    let named = |name: &'static str| [("name", name), protects("name")];
    let plain_door = || door(&[]);
    let pool = |keys: Keys<'_>| part("ai_attack_pool", "pool", 0.0, keys);
    let pool_of = || pool(&[("member_tag", "pack")]);
    let doorway = |keys: Keys<'_>| [vec![plain_door()], path(keys)].concat();
    let go = |arg: &'static str| {
        let own = [
            ("target_tag", "door"),
            SCOPED,
            ("command", "go_to_path_node"),
            ("command_arg", arg),
        ];
        part("switch", "button", 64.0, &own)
    };
    vec![
        Case {
            name: "a scoped switch",
            prefab: doors(&[protects("_tags")], &[]),
            bad: "leaf._tags=door_east",
            cut: "target_tag = door",
            ways: Ways::Either,
        },
        Case {
            name: "a switch for the whole map",
            prefab: [vec![door(&tags("door")), switch(&[])], path(&[])].concat(),
            bad: "leaf._tags=door_east",
            cut: "target_tag = door",
            ways: Ways::Either,
        },
        Case {
            name: "a ghost link",
            prefab: [
                vec![
                    door(&tags("door")),
                    part("ghost_link", "ghost", 32.0, &[("ghost_tags", "door lift")]),
                ],
                path(&[]),
            ]
            .concat(),
            bad: "leaf._tags=door_east",
            cut: "ghost_tags = door",
            ways: Ways::Either,
        },
        Case {
            name: "a pool's spawner",
            prefab: vec![
                pool_of(),
                part(
                    "entity_spawner",
                    "nest",
                    32.0,
                    &[
                        ("_tags", "nest"),
                        ("spawned_tags", "pack"),
                        protects("spawned_tags"),
                    ],
                ),
            ],
            bad: "nest.spawned_tags=pack_east",
            cut: "member_tag = pack",
            ways: Ways::Both,
        },
        Case {
            name: "a pool's enemy, of a class not the engine's",
            prefab: vec![pool_of(), part("grunt", "enemy", 32.0, &tags("pack"))],
            bad: "enemy._tags=pack_east",
            cut: "member_tag = pack",
            ways: Ways::Both,
        },
        Case {
            name: "a pool a switch drives",
            prefab: vec![pool(&tags("door")), switch(&[SCOPED])],
            bad: "pool._tags=door_east",
            cut: "target_tag = door",
            ways: Ways::Both,
        },
        Case {
            name: "a door's path",
            prefab: doorway(&[protects("name")]),
            bad: "shut.name=closed",
            cut: "path = shut",
            ways: Ways::Either,
        },
        Case {
            name: "a waypoint's name another there has",
            prefab: doorway(&[protects("name")]),
            bad: "shut.name=open",
            cut: "next = open",
            ways: Ways::Keep,
        },
        Case {
            name: "a path node",
            prefab: vec![
                door(&[("_tags", "door")]),
                part(
                    "kinematic_waypoint",
                    "shut",
                    0.0,
                    &[("name", "shut"), ("next", "open")],
                ),
                part("kinematic_waypoint", "open", 32.0, &named("open")),
                go("open"),
            ],
            bad: "open.name=ajar",
            cut: "command_arg = open",
            ways: Ways::Either,
        },
        Case {
            name: "a carried lamp",
            prefab: [
                vec![
                    door(&[protects("name")]),
                    part(
                        "light_dynamic",
                        "lamp",
                        16.0,
                        &[
                            ("light", "200"),
                            ("_falloff_range", "64"),
                            ("carrier", "door"),
                        ],
                    ),
                ],
                path(&[]),
            ]
            .concat(),
            bad: "leaf.name=door_east",
            cut: "carrier = door",
            ways: Ways::Either,
        },
        Case {
            name: "a teleporter's destination",
            prefab: vec![
                part("teleport_destination", "exit", 0.0, &named("exit")),
                part("trigger_teleport", "gate", 64.0, &[("target", "exit")]),
            ],
            bad: "exit.name=way_out",
            cut: "target = exit",
            ways: Ways::Either,
        },
        Case {
            name: "a landmark",
            prefab: vec![
                part("teleport_destination", "mark", 0.0, &named("mark")),
                part("teleport_destination", "exit", 32.0, &[("name", "exit")]),
                part(
                    "trigger_teleport",
                    "gate",
                    64.0,
                    &[
                        ("target", "exit"),
                        ("mode", "seamless"),
                        ("landmark", "mark"),
                    ],
                ),
            ],
            bad: "mark.name=porch",
            cut: "landmark = mark",
            ways: Ways::Either,
        },
        Case {
            name: "a spawn's checkpoint",
            prefab: vec![
                part(
                    "level_seam",
                    "seam",
                    0.0,
                    &[
                        ("name", "east"),
                        ("level", "yard"),
                        ("spawn", "west"),
                        protects("name"),
                    ],
                ),
                part("player_spawn", "spawn", 64.0, &[("checkpoint", "east")]),
            ],
            bad: "seam.name=north",
            cut: "checkpoint = east",
            ways: Ways::Either,
        },
        Case {
            name: "a seam's prefetch region",
            prefab: vec![
                part(
                    "level_seam",
                    "seam",
                    0.0,
                    &[("name", "east"), ("target", "yard"), protects("name")],
                ),
                part("level_seam_prefetch", "region", 64.0, &[("seam", "east")]),
            ],
            bad: "seam.name=north",
            cut: "seam = east",
            ways: Ways::Either,
        },
    ]
}
