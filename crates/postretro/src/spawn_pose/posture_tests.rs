// A life state that crouches: the pose named before the pawn exists follows the capsule its spawn leaves.
// See: context/lib/networking.md §Slot lifecycle

use postretro_foundation::{CrouchParams, LifeStatePosture, LifeStateProfile};

use super::*;

/// `class` with a crouch, standing in `alive` and crouched in `down`: a pawn
/// first spawns in `initial`, and one left standing rejoins in `down`.
pub(crate) fn with_crouched_state(class: &mut EntityTypeDescriptor, initial: &str) {
    class.movement.as_mut().unwrap().crouch = Some(CrouchParams {
        half_height: 0.4,
        eye_height: 0.2,
        transition_rate: 15.0,
    });
    let mut down = LifeStateProfile::default();
    down.movement.posture = LifeStatePosture::Crouch;
    class.life_states = Some(postretro_entities::LifeStatesDescriptor {
        initial: initial.into(),
        states: [
            ("alive".into(), LifeStateProfile::default()),
            ("down".into(), down),
        ]
        .into(),
        rejoin: [("alive".into(), "down".into())].into(),
        npc_states: Default::default(),
        state_ids: Default::default(),
        table_revision: 0,
    });
}

fn carried() -> CarriedState {
    CarriedState {
        life_state: Some("alive".into()),
        ..Default::default()
    }
}

/// A seat whose carried life state rejoins crouched, with its hint resolved.
fn crouched_seat(offered: Option<UnbackedSpawn>) -> (Fixture, ResolvedSpawn) {
    let mut fixture = Fixture::new();
    for class in &mut fixture.descriptors {
        with_crouched_state(class, "alive");
    }
    // The registry numbers the states a spawn installs.
    let mut lowered = postretro_entities::DataRegistry::default();
    lowered.replace_entity_types(std::mem::take(&mut fixture.descriptors));
    fixture.descriptors = lowered.entities;
    let seat = fixture.admit(7);
    fixture.seats.set_carried_state(seat, Some(carried()));
    let mut resolver = SpawnPoseResolver::default();
    if let Some(spawn) = offered {
        resolver.set_unbacked_source(Some(Box::new(OfferOne {
            seat,
            spawn,
            consumed: Default::default(),
        })));
    }
    let spawn = fixture.resolve(&mut resolver, seat).unwrap();
    (fixture, spawn)
}

// Regression: the hint took the class's standing eye, 0.7 m above the pawn a
// crouched life state spawns.
#[test]
fn a_hint_for_a_seat_that_rejoins_crouched_is_its_pawns_eye() {
    let (mut fixture, spawn) = crouched_seat(None);
    let pawn = fixture.spawn_carrying(&spawn, Some(&carried()));
    assert_pawn_at_pose(&fixture, pawn, spawn.pose());
    let start = fixture.points[1].origin;
    assert!(
        spawn
            .pose()
            .eye
            .distance(start + Vec3::Y * (0.4 + 0.4 + 0.2))
            < 1e-5
    );
}

#[test]
fn an_unbacked_spawn_that_rejoins_crouched_keeps_its_eye_at_the_named_pose() {
    let (mut fixture, spawn) = crouched_seat(Some(scout_pose()));
    let pawn = fixture.spawn_carrying(&spawn, Some(&carried()));
    assert_eq!(spawn.pose(), scout_pose().pose);
    assert_pawn_at_pose(&fixture, pawn, scout_pose().pose);
}
