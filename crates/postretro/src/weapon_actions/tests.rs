// Which bodies the driver writes, what it leaves alone, and what a frame costs.
// See: context/lib/entity_model.md §7b

use WeaponClipAction as Action;
use postretro_entities::components::mesh::{ActionClip, ActionLayer, MeshComponent};
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_foundation::{ReloadStyle, WeaponClipAction};

use super::TickOutcome;
use super::dev_body_test_fixtures::{AT_TICK, DevBody};
use super::machine_test_fixtures::{MachineRig, Press, TICK, reloading, weapon};
use crate::alloc_probe::AllocSnapshot;

fn reloading_rig(actions: &[Action]) -> MachineRig {
    let rig = MachineRig::new(vec![weapon("rifle", actions, |weapon| {
        weapon.resource = reloading(ReloadStyle::Magazine, 1500);
    })]);
    rig.edit_weapon(0, |weapon| weapon.magazine -= 3);
    rig
}

#[test]
fn only_the_local_player_of_a_peer_that_runs_its_weapons_plays_an_action() {
    let mut rig = reloading_rig(&[Action::Reload]);
    let stale = ActionLayer::playing(ActionClip {
        clip_index: 0,
        time: 0.1,
        looping: false,
    });
    let teammate = rig.spawn_pawn();
    let dirty = |rig: &MachineRig, entity| {
        let mut registry = rig.ctx.registry.borrow_mut();
        let mesh = registry.get_component::<MeshComponent>(entity).unwrap();
        let mut mesh = mesh.clone();
        mesh.animation.as_mut().unwrap().action = stale;
        registry.set_component(entity, mesh).unwrap();
    };
    dirty(&rig, teammate);
    rig.tick(Press::Reload);
    assert!(rig.frame(0.5).blend().is_some());
    assert_eq!(rig.layer_on(teammate).blend(), None, "not the local pawn");

    let clock = rig.clock(0.5);
    rig.present(clock, true);
    let layer = rig.layer_on(rig.pawn).blend();
    assert_eq!(layer, None, "a connected client's machine runs no reload");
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
    body.weapon_state(WieldableState::Reloading, 1500, 600);
    body.present(false, AT_TICK);
    let after = mesh(&body);
    assert!(body.animation().action.blend().is_some());
    assert_eq!(before, after);
    assert_eq!(
        serde_json::to_value(&before).unwrap(),
        serde_json::to_value(&after).unwrap()
    );
}

/// Every tick is watched and every frame drawn, through a fade, a reload and rest.
#[test]
fn watching_and_presenting_an_action_allocates_nothing() {
    let mut rig = reloading_rig(&[Action::Reload, Action::Idle]);
    rig.set_crossfade(Action::Idle, 100.0);
    rig.tick(Press::Reload);
    rig.frame(0.5);
    let nothing = TickOutcome {
        weapon_events: &[],
        reloads: &[],
    };
    let clock = rig.clock(0.5);
    let watch = |rig: &mut MachineRig, frames: u32| {
        let probe = AllocSnapshot::arm();
        for _ in 0..frames {
            rig.observe(&nothing);
            rig.present(clock, false);
        }
        probe.allocs_since()
    };
    assert_eq!(watch(&mut rig, 8), 0, "mid-reload");
    assert_eq!(rig.frame(0.5).action().unwrap().0, Action::Reload);
    rig.edit_weapon(0, |weapon| weapon.state = WieldableState::Idle);
    assert_eq!(watch(&mut rig, 60), 0, "fading to idle, and idling");
    let (action, time) = rig.frame(0.5).action().unwrap();
    assert_eq!(action, Action::Idle);
    assert!((time - 59.5 * TICK).abs() < 1.0e-3, "{time} s");
}
