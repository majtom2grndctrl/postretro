// When a player was last hit, and what they are drawn doing, past a swap.

use postretro_collision::EnvironmentVolumes;

use super::*;
use crate::seam_carry::animation::tests::{BODY, animation, body, running};

fn pawn(registry: &mut EntityRegistry, last_hit_tick: Option<u64>) -> EntityId {
    let pawn = registry.spawn(Transform::default());
    let layers = DefenseLayersComponent {
        last_hit_tick,
        ..Default::default()
    };
    registry.set_component(pawn, layers).unwrap();
    walks(registry, pawn);
    pawn
}

fn walks(registry: &mut EntityRegistry, pawn: EntityId) {
    let class = crate::spawn_pose::tests::movement_descriptor("player", 0.4, 0.8, 0.5);
    let movement = PlayerMovementComponent::from_descriptor(&class.movement.unwrap());
    registry.set_component(pawn, movement).unwrap();
}

/// What the local player `left` carries goes to `heir`.
fn hand(registry: &mut EntityRegistry, left: EntityId, heir: EntityId, at_seam: bool) {
    registry.mark_local_player_pawn(left).unwrap();
    let carried = CarriedBody::of(registry, None).unwrap();
    let volumes = EnvironmentVolumes::empty();
    let environment = EnvironmentView::new(-9.81, &volumes, &[]);
    carried.hand_to(heir, at_seam, registry, environment, &MeshClipTables::new());
}

// The host's tick runs on through a swap, so a shield waits out the delay it had left,
// wherever the player stands.
#[test]
fn a_shield_waits_from_the_hit_it_took_in_the_level_left() {
    for at_seam in [true, false] {
        let mut registry = EntityRegistry::new();
        let left = pawn(&mut registry, Some(41));
        let heir = pawn(&mut registry, None);
        hand(&mut registry, left, heir, at_seam);
        let layers = registry.get_component::<DefenseLayersComponent>(heir);
        assert_eq!(layers.unwrap().last_hit_tick, Some(41));
    }
}

#[test]
fn a_body_is_drawn_doing_what_it_did_wherever_it_stands() {
    for at_seam in [true, false] {
        let mut registry = EntityRegistry::new();
        let left = running(&mut registry);
        let heir = body(&mut registry, BODY, 0, 1);
        for pawn in [left, heir] {
            walks(&mut registry, pawn);
        }
        hand(&mut registry, left, heir, at_seam);
        assert_eq!(animation(&registry, heir).current_state, "run");
    }
}
