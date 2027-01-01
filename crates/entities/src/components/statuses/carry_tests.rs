// A status goes on where it stood, on the pawn that stands in for its bearer.

use std::sync::Arc;

use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::status::{StatusDeclaration, StatusPresentation, StatusStacking};

use super::*;
use crate::components::health::HealthComponent;
use crate::components::statuses::StatusApplyOutcome;
use crate::registry::Transform;

const BURN: u16 = 0;
const MARK: u16 = 1;

fn declared(name: &str) -> StatusDeclaration {
    StatusDeclaration {
        name: name.to_string(),
        damage: 1.0,
        damage_type: None,
        tick_ms: 500.0,
        tick_ticks: 30,
        duration_ms: Some(2_000.0),
        duration_ticks: Some(120),
        stacking: StatusStacking::Stack,
        max_stacks: 4,
        presentation: StatusPresentation::default(),
    }
}

fn registry() -> EntityRegistry {
    let mut registry = EntityRegistry::new();
    registry.set_defense_vocabulary(Arc::new(DefenseVocabulary {
        layers: Vec::new(),
        damage_types: Vec::new(),
        default_damage_type: None,
        statuses: ["burn", "mark"].map(declared).to_vec(),
    }));
    registry
}

fn body(registry: &mut EntityRegistry) -> EntityId {
    let body = registry.spawn(Transform::default());
    let health = serde_json::from_value(serde_json::json!({ "max": 100.0 })).unwrap();
    registry
        .set_component(body, HealthComponent::from_descriptor(&health))
        .unwrap();
    body
}

#[test]
fn an_heir_goes_on_with_the_statuses_and_names_nobody_left_behind() {
    let mut registry = registry();
    let [bearer, burner] = [(); 2].map(|()| body(&mut registry));
    let [own, torch] = ["weapon.own", "weapon.torch"].map(|id| registry.intern_status_source(id));
    let stamp = |attacker| {
        Some(AllegianceStamp {
            attacker,
            faction: 2.0,
        })
    };
    registry.set_status_applications_immediate(true);
    for _ in 0..2 {
        registry.advance_host_tick();
        let applier = StatusApplier::Entity(burner);
        registry.apply_status(bearer, BURN, applier, torch, stamp(burner));
    }
    let applier = StatusApplier::Entity(bearer);
    registry.apply_status(bearer, MARK, applier, own, stamp(bearer));
    // Someone else's, which stays where it is.
    registry.apply_status(burner, MARK, applier, own, None);
    registry.set_status_applications_immediate(false);
    registry.apply_status(bearer, MARK, StatusApplier::Source(torch), torch, None);
    let had: Vec<_> = (registry.statuses().sets().iter())
        .filter(|set| set.entity == bearer)
        .flat_map(|set| set.instances().copied())
        .collect();
    assert_eq!(had.len(), 2);

    let carried = registry.statuses_of(bearer);
    registry.clear_for_level_unload();
    let heir = body(&mut registry);
    assert_ne!(heir, bearer);
    registry.inherit_statuses(heir, &carried);

    let [set] = registry.statuses().sets() else {
        panic!("the heir's alone");
    };
    let kept: Vec<_> = set.instances().copied().collect();
    assert_eq!((set.entity, kept.len()), (heir, 2));
    for (kept, had) in kept.iter().zip(&had) {
        let same_but = StatusInstance {
            applier: had.applier,
            stamp: had.stamp,
            ..*kept
        };
        assert_eq!(same_but, *had, "stacks, ticks and time left as they stood");
        assert_eq!(kept.stamp.map(|stamp| stamp.faction), Some(2.0));
    }
    assert_eq!(kept[0].applier, StatusApplier::Source(torch));
    assert_eq!(kept[1].applier, StatusApplier::Entity(heir));
    assert_eq!(kept[1].stamp, stamp(heir));

    let [latched] = registry.statuses().pending() else {
        panic!("the one the next tick counts");
    };
    assert_eq!((latched.target, latched.status), (heir, MARK));

    // The heir's own next hit lands on the instance it brought.
    registry.set_status_applications_immediate(true);
    registry.advance_host_tick();
    let again = registry.apply_status(heir, MARK, StatusApplier::Entity(heir), own, stamp(heir));
    assert_eq!(again, Some(StatusApplyOutcome::Refreshed));
}
