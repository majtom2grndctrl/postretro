//! The puzzle pair: a bent hallway over a pit, by its ledges, both ways.

use super::*;

/// From the start to the mouth, less the wall to hop.
const TO_THE_WALL: [(f32, f32); 5] = [
    (-1504.0, 320.0),
    (-1504.0, 32.0),
    (-1264.0, 32.0),
    (-1080.0, 160.0),
    (-1000.0, 256.0),
];
const NOOK_WEST: (f32, f32) = (-376.0, 256.0);
const NOOK_EAST: (f32, f32) = (376.0, -256.0);
/// Each jump from the west: where it leaves, and where it lands.
const JUMPS: [((f32, f32), (f32, f32)); 6] = [
    ((-376.0, 200.0), (-376.0, 0.0)),
    ((-282.0, -256.0), (-70.0, -256.0)),
    ((0.0, -202.0), (0.0, -30.0)),
    ((32.0, 54.0), (32.0, 232.0)),
    ((102.0, 256.0), (312.0, 256.0)),
    ((376.0, -30.0), (376.0, -240.0)),
];
/// Where the walk turns a corner on the first ledge and the last.
const CORNERS: [(f32, f32); 2] = [(-376.0, -256.0), (376.0, 256.0)];
/// The steps up from the pit, and off them to the first ledge.
const STEPS: [(f32, f32); 4] = [
    (-376.0, -240.0),
    (-296.0, -230.0),
    (-296.0, 28.0),
    (-376.0, 20.0),
];

impl Walk {
    fn over_the_ledges(&mut self, from: usize, to: usize) {
        for (index, &(edge, landing)) in JUMPS.iter().enumerate().take(to).skip(from) {
            match index {
                1 => self.walk(&[CORNERS[0]]),
                5 => self.walk(&[CORNERS[1]]),
                _ => (),
            }
            self.jump(edge, landing);
            assert!(self.place().z > 0.0, "jump {index} fell: {}", self.place());
        }
    }

    fn back_over_the_ledges(&mut self) {
        for (index, &(landing, edge)) in JUMPS.iter().enumerate().rev() {
            // A ledge ends where the next begins to leave: turn about on it.
            self.jump(edge_of(index, edge), landing_of(index, landing));
            assert!(
                self.place().z > 0.0,
                "jump {index} back fell: {}",
                self.place()
            );
            match index {
                5 => self.walk(&[CORNERS[1]]),
                1 => self.walk(&[CORNERS[0]]),
                _ => (),
            }
        }
    }
}

/// Where a jump back over `JUMPS[index]` leaves.
fn edge_of(index: usize, landing: (f32, f32)) -> (f32, f32) {
    match index {
        0 => (landing.0, 32.0),
        1 => (-104.0, landing.1),
        2 => (landing.0, -56.0),
        3 => (landing.0, 200.0),
        4 => (280.0, landing.1),
        _ => (landing.0, -200.0),
    }
}

/// Where it lands, some way in from the ledge's edge.
fn landing_of(index: usize, edge: (f32, f32)) -> (f32, f32) {
    match index {
        0 => (edge.0, 240.0),
        1 => (-300.0, edge.1),
        2 => (edge.0, -240.0),
        3 => (edge.0, 20.0),
        4 => (70.0, edge.1),
        _ => (edge.0, 0.0),
    }
}

#[test]
#[ignore = "the puzzle pair baked, and a GPU"]
fn a_seam_pair_walk_over_the_ledges_and_back() {
    let test = "a_seam_pair_walk_over_the_ledges_and_back";
    let Some(mut walk) = Walk::into("puzzle-seam", test) else {
        return;
    };
    walk.walk(&TO_THE_WALL);
    walk.jump((-950.0, 256.0), (-850.0, 256.0));
    walk.walk(&[(-640.0, 256.0), NOOK_WEST]);
    walk.over_the_ledges(0, JUMPS.len());
    assert_eq!(walk.map(), "b");
    assert!(!walk.crossings[0].1, "the maps changed under a jump");

    // Out, over the deck, and back in.
    walk.walk(&[
        NOOK_EAST,
        (640.0, -256.0),
        (640.0, -150.0),
        (860.0, -150.0),
        (860.0, -430.0),
    ]);
    walk.walk(&[
        (1080.0, -430.0),
        (860.0, -430.0),
        (860.0, -150.0),
        (640.0, -150.0),
    ]);
    walk.walk(&[(640.0, -256.0), NOOK_EAST]);
    walk.back_over_the_ledges();
    assert_eq!(walk.map(), "a");
    walk.walk(&[NOOK_WEST, (-640.0, 256.0), (-860.0, 256.0)]);
    walk.jump((-874.0, 256.0), (-980.0, 256.0));
    walk.assert_no_fallback();
    assert_eq!(walk.crossings.len(), 2);
}

#[test]
#[ignore = "the puzzle pair baked, and a GPU"]
fn a_seam_pair_walk_that_falls_turns_back_and_dies_goes_on() {
    let test = "a_seam_pair_walk_that_falls_turns_back_and_dies_goes_on";
    let Some(mut walk) = Walk::into("puzzle-seam", test) else {
        return;
    };
    walk.walk(&TO_THE_WALL);
    walk.jump((-950.0, 256.0), (-850.0, 256.0));
    walk.walk(&[(-640.0, 256.0), NOOK_WEST]);
    // Into the pit's far part, and up again by the steps.
    walk.over_the_ledges(0, 2);
    walk.walk(&[(-150.0, -256.0)]);
    walk.until("they land", Walk::grounded);
    assert!(walk.place().z < -100.0, "in the pit");
    walk.walk(&STEPS);
    assert!(walk.place().z > 0.0, "and out: {}", walk.place());
    // Turned back, they come out at B's shut end. In once more, and it is A.
    assert_eq!((walk.map().as_str(), walk.crossings.len()), ("b", 1));
    let home = |walk: &mut Walk| {
        walk.jump((-376.0, 32.0), (-376.0, 240.0));
        walk.walk(&[NOOK_WEST, (-700.0, 256.0)]);
    };
    home(&mut walk);
    walk.walk(&[NOOK_WEST]);
    walk.over_the_ledges(0, 1);
    assert_eq!(walk.map(), "a", "the way in leads back");
    home(&mut walk);
    walk.walk(&[(-860.0, 256.0), NOOK_WEST]);
    walk.over_the_ledges(0, 3);
    assert_eq!((walk.map().as_str(), walk.crossings.len()), ("b", 3));

    // A death over the pit: the player starts again, and nothing is stuck.
    walk.heals = false;
    let ctx = script_ctx(&walk.rig.app);
    let pawn = walk.pawn();
    let mut registry = ctx.registry.borrow_mut();
    let mut health = registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .clone();
    health.set_current_absolute(0.0);
    registry.set_component(pawn, health).unwrap();
    drop(registry);
    walk.until("they live again", |walk| {
        let ctx = script_ctx(&walk.rig.app);
        let registry = ctx.registry.borrow();
        let pawn = registry.local_player_movement_pawn();
        pawn.is_some_and(|pawn| {
            registry
                .get_component::<HealthComponent>(pawn)
                .unwrap()
                .current
                > 0.0
        }) && walk.grounded()
    });
    println!("lives again in {} at {}", walk.map(), walk.place());
    walk.assert_no_fallback();
}
