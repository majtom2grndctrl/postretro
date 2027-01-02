use std::collections::{HashMap, HashSet};

use glam::Vec3;
use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::components::light::LightComponent;
use postretro_entities::data_descriptors::{LightDescriptor, WhenFull};
use postretro_entities::{ComponentKind, EntityId, Transform};

use super::dropped_scene::{Press, Scene};
use crate::scripting::builtins::MapEntity;
use crate::scripting::builtins::data_archetype::apply_data_archetype_dispatch;
use crate::scripting::builtins::wieldable_inventory::acquire_wieldable;

const HERE: Vec3 = Vec3::new(0.0, 1.0, 0.5);

/// A pistol with a light and an emitter, as the map placed and tuned it.
fn placed_pistol(scene: &mut Scene) -> EntityId {
    let pistol = scene.descriptor_mut("pistol");
    pistol.light = Some(LightDescriptor {
        color: [1.0, 0.5, 0.0],
        intensity: 2.0,
        range: 4.0,
        is_dynamic: true,
    });
    pistol.emitter = Some(BillboardEmitterComponent::new("smoke"));
    let placement = MapEntity {
        map_ordinal: None,
        classname: "pistol".to_string(),
        origin: HERE,
        angles: Vec3::ZERO,
        key_values: HashMap::from([
            ("initial_range".to_string(), "9".to_string()),
            ("initial_particles".to_string(), "steam".to_string()),
        ]),
        tags: Vec::new(),
    };
    let mut registry = scene.ctx.registry.borrow_mut();
    apply_data_archetype_dispatch(
        &[placement],
        &scene.descriptors,
        &HashSet::new(),
        &mut registry,
        None,
    );
    let (pistol, _) = registry
        .iter_with_kind(ComponentKind::Light)
        .next()
        .unwrap();
    pistol
}

fn shown(scene: &Scene, item: EntityId) -> (Option<LightComponent>, Option<String>) {
    let registry = scene.ctx.registry.borrow();
    let emitter = registry.get_component::<BillboardEmitterComponent>(item);
    (
        registry.get_component::<LightComponent>(item).ok().cloned(),
        emitter.ok().map(|emitter| emitter.particles.clone()),
    )
}

#[test]
fn taken_weapon_removes_light_and_emitter_and_dropped_weapon_restores_both() {
    for let_go in [Press::Drop, Press::Trade] {
        let mut scene = Scene::new(WhenFull::Leave, 1);
        let pawn = scene.pawns[0];
        let pistol = placed_pistol(&mut scene);
        let (placed_light, _) = shown(&scene, pistol);

        scene.tick(&[(pawn, Press::Use)]);
        assert_eq!(scene.in_hand(pawn), Some(pistol));
        assert_eq!(shown(&scene, pistol), (None, None));

        scene.place("shotgun", HERE);
        scene.tick(&[(pawn, let_go)]);
        assert!(scene.on_floor(pistol));
        let lies_at = {
            let registry = scene.ctx.registry.borrow();
            registry
                .get_component::<Transform>(pistol)
                .unwrap()
                .position
        };
        assert_ne!(lies_at, HERE);
        let expected = LightComponent {
            origin: lies_at.to_array(),
            ..placed_light.unwrap()
        };
        assert_eq!(expected.falloff_range, 9.0);
        assert_eq!(
            shown(&scene, pistol),
            (Some(expected), Some("steam".to_string())),
            "as the map tuned it, where it lies"
        );
    }
}

#[test]
fn a_weapon_handed_over_directly_leaves_neither_behind() {
    let mut scene = Scene::new(WhenFull::Leave, 1);
    let pawn = scene.pawns[0];
    let pistol = placed_pistol(&mut scene);
    acquire_wieldable(&mut scene.ctx.registry.borrow_mut(), pawn, pistol).expect("a free slot");
    assert_eq!(shown(&scene, pistol), (None, None));
}
