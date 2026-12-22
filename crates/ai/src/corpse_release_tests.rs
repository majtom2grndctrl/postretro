// Shipped dev enemies let go of a target that dies and turn on a living one.
// See: context/lib/entity_model.md §7c (Target selection holds no aliveness policy)

use super::*;

/// Every archetype the dev mod registers whose behavior declares an attack.
fn fighters(manifest: &ModManifestResult) -> Vec<String> {
    manifest
        .entities
        .iter()
        .filter(|entity| {
            entity
                .behavior
                .as_ref()
                .is_some_and(|behavior| !behavior.attacks.is_empty())
        })
        .map(|entity| entity.canonical_name.clone().expect("a named archetype"))
        .collect()
}

const NOTICE_TICKS: usize = 300;

impl Shipped {
    fn target(&self, enemy: EntityId) -> Option<EntityId> {
        self.reg
            .get_component::<BrainComponent>(enemy)
            .unwrap()
            .acquired_target
    }

    /// Ticks until `enemy` holds `target`, within `NOTICE_TICKS`.
    fn ticks_to_target(&mut self, enemy: EntityId, target: EntityId) -> Option<usize> {
        (0..NOTICE_TICKS).find(|_| {
            self.tick();
            self.target(enemy) == Some(target)
        })
    }
}

// Regression: with no `targetDied` row these graphs kept a dead target, and
// aimed at the corpse until a living one came a metre nearer than it.
#[test]
fn shipped_fighters_leave_a_corpse_for_a_living_target_farther_away() {
    let manifest = dev_manifest();
    let fighters = fighters(&manifest);
    assert!(fighters.len() > 14, "{fighters:?}");
    let mut stuck = Vec::new();
    for name in &fighters {
        let mut shipped = Shipped::new(manifest.clone(), Vec3::new(4.0, 0.0, 0.0));
        let enemy = shipped.spawn(name);
        let first = shipped.player;
        assert!(
            shipped.ticks_to_target(enemy, first).is_some(),
            "{name} engages the first player: {}",
            shipped.path(enemy)
        );

        // What the death sweep leaves on a downed player.
        let mut health = shipped
            .reg
            .get_component::<HealthComponent>(first)
            .unwrap()
            .clone();
        health.current = 0.0;
        health.death_handled = true;
        shipped.reg.set_component(first, health).unwrap();
        let second = durable_player(&mut shipped.reg, Vec3::new(9.0, 0.0, 0.0));

        if shipped.ticks_to_target(enemy, second).is_none() {
            stuck.push((name, shipped.path(enemy)));
            continue;
        }
        for _ in 0..NOTICE_TICKS {
            shipped.tick();
            assert_ne!(
                shipped.target(enemy),
                Some(first),
                "{name} returns to the corpse"
            );
        }

        // A revive re-arms the latch, so the player is a target again.
        postretro_entities::components::health::set_health_absolute(&mut shipped.reg, first, 50.0);
        shipped.reg.despawn(second).unwrap();
        assert!(
            shipped.ticks_to_target(enemy, first).is_some(),
            "{name} engages the revived player: {}",
            shipped.path(enemy)
        );
    }
    assert!(stuck.is_empty(), "still aiming at the corpse: {stuck:?}");
}
