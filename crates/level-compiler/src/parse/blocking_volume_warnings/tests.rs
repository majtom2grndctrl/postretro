use log::Level;
use postretro_test_log_capture::LogCapture;

use crate::map_format::MapFormat;
use crate::parse::parse_map_file;

/// A brush from a floor plan, counter-clockwise from above, and its heights.
/// Every number here is in map units.
fn prism(plan: &[[i32; 2]], bottom: i32, top: i32) -> String {
    let texture = "tex 0 0 0 1 1";
    let mut brush = format!(
        "{{\n( 0 0 {bottom} ) ( 1 0 {bottom} ) ( 0 1 {bottom} ) {texture}\n\
         ( 0 0 {top} ) ( 0 1 {top} ) ( 1 0 {top} ) {texture}\n"
    );
    for (index, [x, y]) in plan.iter().enumerate() {
        let [next_x, next_y] = plan[(index + 1) % plan.len()];
        brush += &format!("( {x} {y} 0 ) ( {x} {y} 1 ) ( {next_x} {next_y} 0 ) {texture}\n");
    }
    brush + "}\n"
}

fn block([x0, y0, z0]: [i32; 3], [x1, y1, z1]: [i32; 3]) -> String {
    prism(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]], z0, z1)
}

fn entity(classname: &str, keys: &[(&str, &str)], brushes: &[String]) -> String {
    let keys: String = keys
        .iter()
        .map(|(key, value)| format!("\"{key}\" \"{value}\"\n"))
        .collect();
    let brushes = brushes.concat();
    format!("{{\n\"classname\" \"{classname}\"\n{keys}{brushes}}}\n")
}

/// `blocks` as its key would hold it, blank for everyone.
fn volume(blocks: &str, brushes: &[String]) -> String {
    entity("blocking_volume", &[("blocks", blocks)], brushes)
}

fn spawn(origin: &str) -> String {
    entity("player_spawn", &[("origin", origin)], &[])
}

fn destination(name: &str, origin: &str) -> String {
    entity(
        "teleport_destination",
        &[("name", name), ("origin", origin)],
        &[],
    )
}

/// A teleporter region far from everything else.
fn teleporter(keys: &[(&str, &str)]) -> String {
    let region = block([2000, 2000, 0], [2064, 2064, 64]);
    entity("trigger_teleport", keys, &[region])
}

/// A mover along `path`, whose brushes are authored at its first stop.
fn mover(name: &str, keys: &[(&str, &str)], path: &[&str], brushes: &[String]) -> String {
    let stop = |index: usize| format!("{name}_{index}");
    let first = stop(0);
    let mut all = vec![("name", name), ("path", first.as_str())];
    all.extend_from_slice(keys);
    let mut entities = entity("kinematic_mover", &all, brushes);
    for (index, &origin) in path.iter().enumerate() {
        let next = if index + 1 < path.len() {
            stop(index + 1)
        } else {
            String::new()
        };
        entities += &entity(
            "kinematic_waypoint",
            &[
                ("name", stop(index).as_str()),
                ("next", next.as_str()),
                ("origin", origin),
            ],
            &[],
        );
    }
    entities
}

/// What the build says of `entities`' blocking volumes. A worldspawn block,
/// entity 0, goes ahead of them.
fn warnings(entities: &[String]) -> Vec<String> {
    let dir = tempfile::tempdir().expect("create map directory");
    let path = dir.path().join("inline.map");
    let world = entity(
        "worldspawn",
        &[],
        &[block([3000, 3000, 0], [3064, 3064, 64])],
    );
    std::fs::write(&path, world + &entities.concat()).expect("write inline map");
    let capture = LogCapture::start();
    parse_map_file(&path, MapFormat::IdTech2).expect("the map parses");
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Warn && record.message.contains("blocking_volume"))
        .map(|record| record.message)
        .collect()
}

#[track_caller]
fn assert_quiet(entities: &[String]) {
    assert_eq!(warnings(entities), Vec::<String>::new());
}

/// One warning, holding each of `parts`.
#[track_caller]
fn assert_warns_once(entities: &[String], parts: &[&str]) {
    let warnings = warnings(entities);
    assert_eq!(warnings.len(), 1, "{warnings:#?}");
    for part in parts {
        assert!(warnings[0].contains(part), "no `{part}` in {warnings:#?}");
    }
}

// The spawn's feet are 24 units under its origin.
#[test]
fn a_player_spawn_inside_a_volume_that_stops_players_is_named_with_it() {
    let around = [block([-32, -32, 0], [32, 32, 128])];
    for (blocks, stops) in [
        ("", "(stops players and NPCs)"),
        ("players", "(stops players)"),
    ] {
        assert_warns_once(
            &[volume(blocks, &around), spawn("0 0 40")],
            &[
                "[Compiler] entity 2 'player_spawn' at origin \"0 0 40\"",
                "blocking_volume centred at \"0 0 64\"",
                stops,
            ],
        );
    }
    assert_quiet(&[volume("npcs", &around), spawn("0 0 40")]);
}

#[test]
fn a_volume_at_a_player_spawns_feet_counts_and_one_it_stands_on_does_not() {
    let knee_high = volume("players", &[block([-32, -32, 0], [32, 32, 16])]);
    assert_warns_once(
        &[knee_high.clone(), spawn("0 0 24")],
        &["'player_spawn' at origin \"0 0 24\""],
    );
    assert_quiet(&[knee_high, spawn("0 0 40")]);
}

#[test]
fn a_player_spawn_on_the_seam_of_two_brushes_is_inside_and_one_on_an_outer_face_is_not() {
    let west = block([-32, -32, 0], [0, 32, 64]);
    let east = block([0, -32, 0], [32, 32, 64]);
    assert_warns_once(
        &[
            volume("players", &[west.clone(), east]),
            spawn("0 0 24"),
            spawn("32 0 24"),
        ],
        &["entity 2 'player_spawn' at origin \"0 0 24\""],
    );
    assert_quiet(&[volume("players", &[west]), spawn("0 0 24")]);
}

#[test]
fn a_classic_arrival_inside_a_volume_that_stops_players_is_named_once() {
    let around = [block([-32, -32, 0], [32, 32, 64])];
    let classic = teleporter(&[("target", "pad")]);
    let map = |blocks: &str, origin: &str| {
        [
            volume(blocks, &around),
            classic.clone(),
            classic.clone(),
            destination("pad", origin),
        ]
    };
    assert_warns_once(
        &map("players", "8 -8 24"),
        &[
            "[Compiler] teleport_destination `pad` at origin \"8 -8 24\"",
            "blocking_volume centred at \"0 0 32\" (stops players)",
        ],
    );
    assert_quiet(&map("npcs", "8 -8 24"));
    assert_quiet(&map("players", "8 -8 64"));
}

#[test]
fn destinations_no_classic_teleporter_delivers_to_stay_quiet() {
    let stops_all = volume("", &[block([-32, -32, 0], [32, 32, 64])]);
    let inside = |name: &str| destination(name, "0 0 32");
    assert_quiet(&[stops_all.clone(), inside("unused")]);
    assert_quiet(&[
        stops_all,
        teleporter(&[
            ("mode", "seamless"),
            ("target", "there"),
            ("landmark", "here"),
        ]),
        inside("here"),
        destination("there", "500 0 32"),
    ]);
}

/// A platform 64 units across and 16 high, its top at the pivot's height.
fn platform([x, y, z]: [i32; 3]) -> String {
    block([x - 32, y - 32, z - 16], [x + 32, y + 32, z])
}

#[test]
fn a_mover_is_named_with_a_volume_of_any_kind_on_its_path() {
    for (blocks, stops) in [
        ("", "(stops players and NPCs)"),
        ("players", "(stops players)"),
        ("npcs", "(stops NPCs)"),
    ] {
        assert_warns_once(
            &[
                volume(blocks, &[block([-8, -8, 96], [8, 8, 128])]),
                mover("lift", &[], &["0 0 16", "0 0 256"], &[platform([0, 0, 16])]),
            ],
            &[
                "[Compiler] kinematic_mover `lift` centred at \"0 0 8\"",
                "blocking_volume centred at \"0 0 112\"",
                stops,
            ],
        );
    }
}

#[test]
fn a_mover_that_ends_against_a_volume_or_slides_along_one_stays_quiet() {
    // Rises from 16 to `top`, under one volume and beside another.
    let map = |top: &str, beside: i32| {
        [
            volume("", &[block([-64, -64, 128], [64, 64, 160])]),
            volume("", &[block([beside, -64, 0], [beside + 16, 64, 128])]),
            mover("lift", &[], &["0 0 16", top], &[platform([0, 0, 16])]),
        ]
    };
    assert_quiet(&map("0 0 128", 32));
    assert_warns_once(&map("0 0 129", 32), &["centred at \"0 0 144\""]);
    assert_warns_once(&map("0 0 128", 31), &["centred at \"39 0 64\""]);
}

#[test]
fn a_volume_one_unit_thick_midway_is_crossed_straight_or_diagonally() {
    let sheet = volume("npcs", &[block([500, -64, 0], [501, 64, 64])]);
    assert_warns_once(
        &[
            sheet,
            mover(
                "tram",
                &[],
                &["0 0 32", "1000 0 32"],
                &[platform([0, 0, 32])],
            ),
        ],
        &["`tram`"],
    );

    // On the way from (0, 0) to (1000, 1000), across it and then clear of it.
    let diagonal = |x: i32, y: i32| {
        let plan = [
            [x - 20, y + 20],
            [x + 20, y - 20],
            [x + 21, y - 19],
            [x - 19, y + 21],
        ];
        [
            volume("npcs", &[prism(&plan, 0, 64)]),
            mover(
                "tram",
                &[],
                &["0 0 32", "1000 1000 32"],
                &[platform([0, 0, 32])],
            ),
        ]
    };
    assert_warns_once(&diagonal(500, 500), &["`tram`"]);
    // Within the bounds of the leg, well off its line.
    assert_quiet(&diagonal(700, 300));
}

#[test]
fn a_mover_and_a_volume_warn_once_however_many_legs_and_brushes_cross() {
    let entities = [
        volume(
            "",
            &[
                block([200, -64, 0], [216, 64, 64]),
                block([400, -64, 0], [416, 64, 64]),
                // On the second leg alone, as the next volume is.
                block([500, 200, 0], [700, 216, 64]),
            ],
        ),
        volume("", &[block([500, 300, 0], [700, 316, 64])]),
        mover(
            "",
            &[],
            &["0 0 32", "600 0 32", "600 600 32"],
            &[platform([0, 0, 32]), platform([0, 0, 48])],
        ),
    ];
    let warnings = warnings(&entities);
    assert_eq!(warnings.len(), 2, "one for each volume: {warnings:#?}");
    for warning in warnings {
        assert!(
            warning.contains("kinematic_mover centred at \"0 0 32\" crosses"),
            "with no name, its place alone: {warning}"
        );
    }
}

#[test]
fn a_volume_that_passes_between_a_movers_brushes_is_not_crossed() {
    let post = volume("", &[block([500, -8, 0], [516, 8, 64])]);
    let left = block([-32, 32, 0], [32, 64, 64]);
    let right = block([-32, -64, 0], [32, -32, 64]);
    let lintel = block([-32, -64, 64], [32, 64, 80]);
    let doorway = |brushes: &[String]| {
        [
            post.clone(),
            mover("frame", &[], &["0 0 0", "1000 0 0"], brushes),
        ]
    };
    assert_quiet(&doorway(&[left, right, lintel]));
    assert_warns_once(
        &doorway(&[block([-32, -64, 0], [32, 64, 80])]),
        &["`frame`"],
    );
}

/// A blade 2 units thick and 256 long, pivoting at its west end.
fn blade() -> String {
    block([0, -1, 0], [256, 1, 32])
}

const SPINS: [(&str, &str); 2] = [("spin_axis", "0 0 1"), ("spin_speed", "45")];

// At 240 units out the blade's stops, 5° apart, stand 21 units from each
// other. The post stands between two of them, 97.5° round.
#[test]
fn a_spinning_mover_crosses_a_thin_volume_between_two_steps_of_its_turn() {
    let post = |distance: f64, bottom: i32| {
        let angle = 97.5_f64.to_radians();
        let [x, y] = [angle.cos(), angle.sin()].map(|at| (at * distance).round() as i32);
        volume("", &[block([x, y, bottom], [x + 1, y + 1, bottom + 32])])
    };
    let fan = mover("fan", &SPINS, &["0 0 0"], &[blade()]);
    assert_warns_once(&[post(240.0, 0), fan.clone()], &["`fan`"]);
    assert_quiet(&[post(260.0, 0), fan.clone()]);
    // Resting on the plane the blade's top turns in.
    assert_quiet(&[post(240.0, 32), fan]);
}

#[test]
fn a_mover_that_travels_and_spins_is_taken_to_reach_every_turn_on_the_way() {
    // North of the path, where the blade points only once it has turned.
    let north = volume("", &[block([500, 200, 0], [516, 216, 32])]);
    let path = ["0 0 0", "1000 0 0"];
    assert_warns_once(
        &[north.clone(), mover("fan", &SPINS, &path, &[blade()])],
        &["`fan`"],
    );
    // Script can start a spin the map only gives an axis.
    assert_warns_once(
        &[north.clone(), mover("fan", &SPINS[..1], &path, &[blade()])],
        &["`fan`"],
    );
    assert_quiet(&[north, mover("fan", &[], &path, &[blade()])]);
}

/// A map group's own entity and its `members`, each marked as in it.
fn group(id: &str, name: &str, members: &[String]) -> Vec<String> {
    let mark = format!("\n\"_tb_group\" \"{id}\"\n\"classname\"");
    let keys = [
        ("_tb_type", "_tb_group"),
        ("_tb_id", id),
        ("_tb_name", name),
    ];
    std::iter::once(entity("func_group", &keys, &[]))
        .chain(
            members
                .iter()
                .map(|text| text.replace("\n\"classname\"", &mark)),
        )
        .collect()
}

#[test]
fn copies_of_a_group_are_judged_by_their_own_arrival_and_their_own_path() {
    // Each copy's pad and lift share their names with the other copy's.
    let room = |x: i32| {
        let [low, high] = [16, 256].map(|z| format!("{x} 0 {z}"));
        [
            teleporter(&[("target", "pad")]),
            destination("pad", &format!("{x} 500 32")),
            mover("lift", &[], &[&low, &high], &[platform([x, 0, 16])]),
        ]
    };
    let copies = [
        group("1", "room", &room(0)),
        group("2", "room", &room(1000)),
    ]
    .concat();
    assert_quiet(&copies);
    for x in [0, 1000] {
        let over_pad = volume("", &[block([x - 32, 468, 0], [x + 32, 532, 64])]);
        let over_lift = volume("", &[block([x - 8, -8, 96], [x + 8, 8, 128])]);
        assert_warns_once(
            &[copies.clone(), vec![over_pad]].concat(),
            &[&format!("`pad` at origin \"{x} 500 32\""), "a teleport"],
        );
        assert_warns_once(
            &[copies.clone(), vec![over_lift]].concat(),
            &[&format!("`lift` centred at \"{x} 0 8\"")],
        );
    }
}
