// When a player was last hit, past a swap.

use postretro_collision::EnvironmentVolumes;

use super::*;

fn pawn(registry: &mut EntityRegistry, last_hit_tick: Option<u64>) -> EntityId {
    let pawn = registry.spawn(Transform::default());
    let layers = DefenseLayersComponent {
        last_hit_tick,
        ..Default::default()
    };
    registry.set_component(pawn, layers).unwrap();
    let class = crate::spawn_pose::tests::movement_descriptor("player", 0.4, 0.8, 0.5);
    let movement = PlayerMovementComponent::from_descriptor(&class.movement.unwrap());
    registry.set_component(pawn, movement).unwrap();
    pawn
}

// The host's tick runs on through a swap, so a shield waits out the delay it had left,
// wherever the player stands.
#[test]
fn a_shield_waits_from_the_hit_it_took_in_the_level_left() {
    let volumes = EnvironmentVolumes::empty();
    for at_seam in [true, false] {
        let mut registry = EntityRegistry::new();
        let left = pawn(&mut registry, Some(41));
        registry.mark_local_player_pawn(left).unwrap();
        let body = CarriedBody::of(&registry, None).unwrap();
        let heir = pawn(&mut registry, None);
        let environment = EnvironmentView::new(-9.81, &volumes, &[]);
        let tables = MeshClipTables::new();
        body.hand_to(heir, at_seam, &mut registry, environment, &tables);
        let layers = registry.get_component::<DefenseLayersComponent>(heir);
        assert_eq!(layers.unwrap().last_hit_tick, Some(41));
    }
}
