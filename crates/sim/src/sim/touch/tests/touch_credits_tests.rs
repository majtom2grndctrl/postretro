use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{AmmoReserve, EntityId, EntityRegistry, TouchMode};
use postretro_foundation::Credits;

use super::*;

/// One player on a team pack and one across the room, with these shells and
/// this health each.
struct Team {
    registry: EntityRegistry,
    pack: EntityId,
    descriptor: EntityTypeDescriptor,
    toucher: EntityId,
    teammate: EntityId,
}

impl Team {
    fn new(gives: Vec<GiveDescriptor>, toucher: (f32, u32), teammate: (f32, u32)) -> Self {
        let mut descriptor = non_weapon_descriptor("team_pack", TouchMode::Auto, 1.0, gives);
        descriptor.touchable.as_mut().unwrap().credits = Credits::Everyone;
        let mut registry = EntityRegistry::new();
        install_resource_limits(&mut registry, &[("shells", 50.0)]);
        let mut spawn = |(health, shells): (f32, u32), at: Vec3| {
            let pawn = spawn_player_with_health(&mut registry, at, health, 100.0);
            let mut reserve = AmmoReserve::default();
            reserve.set_exact("shells", shells);
            registry.set_component(pawn, reserve).unwrap();
            pawn
        };
        let toucher = spawn(toucher, Vec3::ZERO);
        let teammate = spawn(teammate, Vec3::new(20.0, 0.0, 0.0));
        let pack = spawn_give_item(&mut registry, &descriptor, Vec3::ZERO);
        Self {
            registry,
            pack,
            descriptor,
            toucher,
            teammate,
        }
    }

    /// Run two touch passes and return whether the pack was taken.
    fn touch(&mut self) -> bool {
        let mut system = TouchSystem::default();
        for _ in 0..2 {
            tick_with_edges(
                &mut system,
                &mut self.registry,
                &floor_world(),
                std::slice::from_ref(&self.descriptor),
                &players(&[
                    (PlayerId::Local(self.toucher), self.toucher),
                    (PlayerId::Remote(7), self.teammate),
                ]),
                &[],
                &[],
            );
        }
        self.registry
            .is_marked_for_end_of_frame_removal(self.pack)
            .unwrap()
    }

    fn shells(&self, pawn: EntityId) -> u32 {
        let reserve = self.registry.get_component::<AmmoReserve>(pawn).unwrap();
        reserve.available("shells")
    }

    fn health(&self, pawn: EntityId) -> f32 {
        let health = self.registry.get_component::<HealthComponent>(pawn);
        health.unwrap().current
    }
}

#[test]
fn everyone_is_credited_once_and_the_item_stays_when_it_helps_nobody() {
    let shells = || vec![resource_give("shells", 8.0)];
    for (toucher, teammate, after) in [
        (0, 10, Some((8, 18))),
        (50, 10, Some((50, 18))),
        (10, 50, Some((18, 50))),
        (50, 50, None),
    ] {
        let mut team = Team::new(shells(), (100.0, toucher), (100.0, teammate));
        assert_eq!(team.touch(), after.is_some());
        assert_eq!(
            (team.shells(team.toucher), team.shells(team.teammate)),
            after.unwrap_or((50, 50))
        );
    }
}

#[test]
fn a_teammate_at_zero_health_gets_the_shells_and_no_health() {
    let both = vec![health_give(25.0), resource_give("shells", 8.0)];
    let mut team = Team::new(both, (100.0, 50), (0.0, 0));
    assert!(team.touch(), "the shells help the fallen teammate");
    assert_eq!(team.health(team.teammate), 0.0);
    assert_eq!(team.shells(team.teammate), 8);

    let mut team = Team::new(vec![health_give(25.0)], (100.0, 0), (0.0, 0));
    assert!(!team.touch(), "a heal alone helps nobody");
}
