// When each claw of the dev shadow hunter's swing lands and what it takes, and who of a
// pack gets to claw.
// See: context/lib/entity_model.md §7c (Stances and attacks)

use super::*;

/// Metres on the ground plane, centre to centre: a rounding error inside the
/// claw's 1.8 m reach.
const APART: f32 = 1.79;

/// Ticks from the first claw's entry to each start of the claw, at 60 Hz, on a
/// target standing still in its reach.
const STARTS: [usize; 6] = [0, 36, 72, 108, 144, 180];
/// Ticks from a claw's start to each hit of its cross.
const CROSS: [usize; 3] = [13, 16, 18];

/// Ticks from the first claw's entry to each claw's, and to each hit with the
/// health it took, over `ticks`; `each` runs before every one.
fn claws(
    ticks: usize,
    mut each: impl FnMut(&mut Shipped, usize),
) -> (Vec<usize>, Vec<(usize, f32)>, Vec<Vec3>) {
    let floor = OpenFloor::wide();
    let (world, nav) = (floor.collision_world(), floor.nav_graph());
    let home = brute_home();
    let mut shipped = Shipped::new(dev_manifest(), home + Vec3::X * APART);
    let hunter = spawn_shipped(
        &mut shipped.reg,
        &shipped.manifest,
        &mut shipped.clips,
        "shadow_hunter",
        home,
    );
    let (mut first, mut starts) = (None, Vec::new());
    let (mut hits, mut stood) = (Vec::new(), Vec::new());
    for tick in 0..(4.0 / DT) as usize + ticks {
        if let Some(first) = first {
            if tick - first >= ticks {
                break;
            }
            each(&mut shipped, tick - first);
        }
        let was = shipped.path(hunter);
        let hp = player_hp(&shipped.reg, shipped.player);
        shipped.tick_and_steer(&world, &nav);
        shipped.pose_rate(hunter);
        if shipped.path(hunter) == "claw" {
            if was != "claw" {
                starts.push(tick - *first.get_or_insert(tick));
            }
            let at = shipped.reg.get_component::<Transform>(hunter).unwrap();
            stood.push(at.position);
        }
        let lost = hp - player_hp(&shipped.reg, shipped.player);
        if lost != 0.0 {
            hits.push((tick - first.expect("it hits only while clawing"), lost));
        }
    }
    (starts, hits, stood)
}

#[test]
fn shipped_hunter_claws_hit_three_times_as_the_arm_crosses() {
    let (starts, hits, _) = claws(200, |_, _| {});
    assert_eq!(starts, STARTS);
    let expected: Vec<(usize, f32)> = STARTS
        .iter()
        .flat_map(|start| CROSS.map(|hit| (start + hit, 2.0)))
        .filter(|(tick, _)| *tick < 200)
        .collect();
    assert_eq!(hits, expected, "each claw takes 6, 2 at a time");
}

// Stepping back after the first hit spares the target the rest, and the hunter
// stays planted until its claw is done.
#[test]
fn shipped_hunter_stays_planted_through_its_cross() {
    let (starts, hits, stood) = claws(30, |shipped, tick| {
        if tick == CROSS[0] + 1 {
            shipped.place_player(brute_home() + Vec3::X * 4.0);
        }
    });
    assert_eq!(starts, [0]);
    assert_eq!(hits, [(CROSS[0], 2.0)]);
    let planted = stood[0];
    assert!(
        stood.iter().all(|at| at.distance(planted) < 0.05),
        "{stood:?}"
    );
}

/// Past a claw's reach by the length of a run up to it.
const BACK: f32 = 3.0;

// The dev mod lets three `melee` draws at one target at once.
#[test]
fn a_fourth_shipped_hunter_stays_back_until_another_dies() {
    let floor = OpenFloor::wide();
    let (world, nav) = (floor.collision_world(), floor.nav_graph());
    let target = brute_home();
    let mut shipped = Shipped::new(dev_manifest(), target);
    // The last starts further off, so the other three have the turns.
    let from = [Vec3::X * 6.0, Vec3::Z * 6.0, Vec3::X * -6.0, Vec3::Z * -9.0];
    let pack = from.map(|from| {
        let manifest = &shipped.manifest;
        let at = target + from;
        spawn_shipped(
            &mut shipped.reg,
            manifest,
            &mut shipped.clips,
            "shadow_hunter",
            at,
        )
    });
    let fourth = pack[3];
    let from_target = |shipped: &Shipped, hunter| {
        let at = shipped.reg.get_component::<Transform>(hunter).unwrap();
        at.position.distance(target)
    };

    let ticks = |seconds: f32| (seconds / DT) as usize;
    let mut clawed = [false; 4];
    for tick in 0..ticks(8.0) {
        shipped.tick_and_steer(&world, &nav);
        for (hunter, clawed) in pack.into_iter().zip(&mut clawed) {
            shipped.pose_rate(hunter);
            *clawed |= shipped.path(hunter) == "claw";
        }
        if tick > ticks(5.0) {
            let away = from_target(&shipped, fourth);
            assert!(away > BACK, "tick {tick}: it stands {away} m off");
        }
    }
    assert_eq!(clawed, [true, true, true, false]);

    shipped.reg.despawn(pack[0]).unwrap();
    let came = (0..ticks(3.0)).any(|_| {
        shipped.tick_and_steer(&world, &nav);
        shipped.path(fourth) == "claw"
    });
    assert!(came, "a freed turn brings it in");
}

// Regression: one that could not get up to its target prowled below with a turn to claw.
#[test]
fn a_shipped_hunter_takes_no_turn_on_a_target_out_of_its_way() {
    let (world, nav) = (
        JumpableCorral::collision_world(),
        JumpableCorral::nav_graph(),
    );
    let y = brute_home().y;
    let mut shipped = Shipped::new(dev_manifest(), Vec3::new(5.5, y, 6.0));
    let hunter = spawn_shipped(
        &mut shipped.reg,
        &shipped.manifest,
        &mut shipped.clips,
        "shadow_hunter",
        Vec3::new(1.5, y, 6.0),
    );
    let mut chased = false;
    for _ in 0..(6.0 / DT) as usize {
        shipped.tick_and_steer(&world, &nav);
        shipped.pose_rate(hunter);
        let path = shipped.path(hunter);
        assert!(!["pounce", "prowl", "claw"].contains(&&*path), "{path}");
        chased |= path == "chase";
    }
    assert!(chased);
}
