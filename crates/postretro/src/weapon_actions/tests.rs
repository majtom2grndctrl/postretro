// Which frames put a clip on the player body's action layer, and at what time.
// See: context/lib/testing_guide.md

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::mesh::{ActionBlend, ActionClip, ActionLayer, MeshComponent};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{EntityId, Transform};
use postretro_foundation::PlayerMovementComponent;

use super::dev_body_test_fixtures::{AT_TICK, DevBody, TICK};
use super::present_weapon_actions;
use crate::alloc_probe::AllocSnapshot;
use crate::viewmodel::motion::FrameClock;

const RELOAD_MS: u32 = 1500;

fn layer_on(body: &DevBody, entity: EntityId) -> Option<ActionBlend> {
    let mesh = body.registry.get_component::<MeshComponent>(entity);
    mesh.unwrap().animation.as_ref().unwrap().action.blend()
}

fn action_on(body: &DevBody, entity: EntityId) -> Option<ActionClip> {
    layer_on(body, entity).and_then(|blend| blend.to())
}

/// The `reloading` clip's index and length on the dev player's model.
fn reloading(body: &DevBody) -> (usize, f32) {
    let clips = &body.model.clips;
    let index = clips.iter().position(|clip| clip.name == "reloading");
    let index = index.expect("the dev clip library has `reloading`");
    (index, clips[index].duration)
}

#[test]
fn a_reload_plays_its_clip_fitted_to_the_latched_time() {
    let mut body = DevBody::new();
    let (clip_index, length) = reloading(&body);

    body.present(false, AT_TICK);
    assert_eq!(action_on(&body, body.pawn), None, "an idle weapon");

    for state in [WieldableState::Reloading, WieldableState::ShellLoading] {
        for (total_ms, elapsed_ms) in [(RELOAD_MS, 0), (RELOAD_MS, 600), (500, 200)] {
            body.weapon_state(state, total_ms, elapsed_ms);
            body.present(false, AT_TICK);
            let action = action_on(&body, body.pawn).expect("a reload shows");
            assert_eq!(action.clip_index, clip_index);
            let steady = ActionLayer::playing(action).blend();
            assert_eq!(layer_on(&body, body.pawn), steady, "at full weight");
            assert!(!action.looping, "the fit ends the clip with the reload");
            let expected = length * elapsed_ms as f32 / total_ms as f32;
            assert!(
                (action.time - expected).abs() < 1.0e-4,
                "{state:?} {elapsed_ms}/{total_ms}: {} s, not {expected}",
                action.time
            );
        }
    }

    // Between ticks a frame shows the timer behind the latest tick.
    let half_a_tick_back = FrameClock {
        alpha: 0.5,
        ..AT_TICK
    };
    body.weapon_state(WieldableState::Reloading, RELOAD_MS, 600);
    body.present(false, half_a_tick_back);
    let shown = action_on(&body, body.pawn).unwrap().time;
    let expected = length * (0.6 - 0.5 * TICK) / 1.5;
    assert!((shown - expected).abs() < 1.0e-4, "{shown} s");

    body.weapon_state(WieldableState::Idle, 0, 0);
    body.present(false, AT_TICK);
    assert_eq!(action_on(&body, body.pawn), None, "the reload ended");
}

#[test]
fn a_reload_with_no_duration_plays_nothing() {
    let mut body = DevBody::new();
    body.weapon_state(WieldableState::Reloading, 0, 0);
    body.present(false, AT_TICK);
    assert_eq!(action_on(&body, body.pawn), None);
}

#[test]
fn only_the_local_player_of_a_peer_that_runs_its_weapons_plays_a_reload() {
    let mut body = DevBody::new();
    let mesh = body
        .registry
        .get_component::<MeshComponent>(body.pawn)
        .unwrap()
        .clone();
    let stale = ActionClip {
        clip_index: 0,
        time: 0.1,
        looping: false,
    };
    let mut spawn = |player: bool| {
        let mut mesh = mesh.clone();
        mesh.animation.as_mut().unwrap().action = ActionLayer::playing(stale);
        let id = body.registry.spawn(Transform::default());
        body.registry.set_component(id, mesh).unwrap();
        if player {
            let movement = body
                .registry
                .get_component::<PlayerMovementComponent>(body.pawn)
                .unwrap()
                .clone();
            body.registry.set_component(id, movement).unwrap();
        }
        id
    };
    let (teammate, npc) = (spawn(true), spawn(false));
    body.weapon_state(WieldableState::Reloading, RELOAD_MS, 600);

    body.present(false, AT_TICK);
    assert!(action_on(&body, body.pawn).is_some());
    assert_eq!(action_on(&body, teammate), None, "not the local pawn");
    assert_eq!(action_on(&body, npc), Some(stale), "never written");

    // Nor does an NPC body with a reloading weapon in hand, even named as the pawn.
    let reloading = body.registry.get_component::<WeaponComponent>(body.rifle);
    let reloading = reloading.unwrap().clone();
    let weapon = body.registry.spawn(Transform::default());
    body.registry.set_component(weapon, reloading).unwrap();
    let mut held = Inventory::default();
    held.wieldables[0] = Some(weapon);
    body.registry.set_component(npc, held).unwrap();
    present_weapon_actions(&mut body.registry, &body.store, Some(npc), false, AT_TICK);
    assert_eq!(action_on(&body, npc), Some(stale));
    assert_eq!(action_on(&body, body.pawn), None, "no longer local");

    body.present(false, AT_TICK);
    body.present(true, AT_TICK);
    assert_eq!(action_on(&body, body.pawn), None, "a connected client");
}

#[test]
fn a_body_without_the_state_plays_nothing() {
    let mut body = DevBody::new();
    let mut mesh = body
        .registry
        .get_component::<MeshComponent>(body.pawn)
        .unwrap()
        .clone();
    let states = &mut mesh.animation.as_mut().unwrap().states;
    assert!(states.remove("rifle_reload").is_some());
    body.registry.set_component(body.pawn, mesh).unwrap();
    body.weapon_state(WieldableState::Reloading, RELOAD_MS, 600);
    body.present(false, AT_TICK);
    assert_eq!(action_on(&body, body.pawn), None);
}

/// The frame writes the layer in place, so what is saved and what equality sees
/// of the mesh stay as they were.
#[test]
fn an_action_changes_neither_the_saved_mesh_nor_its_equality() {
    let mut body = DevBody::new();
    let mesh = |body: &DevBody| {
        let mesh = body.registry.get_component::<MeshComponent>(body.pawn);
        mesh.unwrap().clone()
    };
    let before = mesh(&body);
    body.weapon_state(WieldableState::Reloading, RELOAD_MS, 600);
    body.present(false, AT_TICK);
    let after = mesh(&body);
    assert!(action_on(&body, body.pawn).is_some());
    assert_eq!(before, after);
    assert_eq!(
        serde_json::to_value(&before).unwrap(),
        serde_json::to_value(&after).unwrap()
    );
}

#[test]
fn presenting_a_reload_allocates_nothing() {
    let mut body = DevBody::new();
    body.weapon_state(WieldableState::Reloading, RELOAD_MS, 600);
    body.present(false, AT_TICK);
    let control = AllocSnapshot::arm();
    let boxed = std::hint::black_box(Box::new([0u8; 32]));
    assert!(control.allocs_since() >= 1, "the probe sees an allocation");
    drop(boxed);

    let probe = AllocSnapshot::arm();
    for _ in 0..8 {
        body.present(false, AT_TICK);
    }
    assert_eq!(probe.allocs_since(), 0);
    assert!(action_on(&body, body.pawn).is_some());
}
