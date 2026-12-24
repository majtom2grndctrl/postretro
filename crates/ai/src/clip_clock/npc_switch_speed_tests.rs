// A clip-timed switch by an NPC whose switch speed reads its own state: the
// clip's event ends the lower whatever the speed, and the timer that takes
// over when the activity ends is the composed one.
// See: context/lib/entity_model.md §7c · context/lib/scripting.md §11 (Adopters)

use super::*;
use postretro_entities::ScriptCtx;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_foundation::{NumberOrIr, WeaponSpeedDescriptor};
use postretro_sim::sim::weapon_speeds::{WeaponSpeeds, evaluate_weapon_speeds};
use std::rc::Rc;

const HASTE: &str = "haste";

/// [`switch_scene`] with a 200 ms lower and a 300 ms raise, whose NPC switches
/// at its `@state.haste`, written to `speed`.
fn hasty_scene(events: &[(&'static str, f32)], speed: f32) -> (Scene, EntityId) {
    let mut graph = switch_graph(Some("drawn"), true);
    // Somewhere to leave `draw` for: `idle` would only draw again.
    let rest = act("idle", None);
    graph.envelope.activities.insert("rest".into(), rest);
    let (mut scene, enemy) = switch_scene(&graph, events, 200, 300, false);
    let weapon_speed = WeaponSpeedDescriptor {
        switch: Some(NumberOrIr::Ir(IrNode::Input {
            name: format!("@state.{HASTE}"),
            owner: None,
        })),
        reload: None,
    };
    let component = WeaponSpeedComponent::from_descriptor(&weapon_speed, Some(CLASS));
    let ctx = ScriptCtx::new();
    let mut owner = scene.descriptors.last().unwrap().clone();
    owner.weapon_speed = Some(weapon_speed);
    ctx.data_registry.borrow_mut().upsert_entity_type(owner);
    scene
        .reg
        .set_weapon_speeds(Some(Rc::new(WeaponSpeeds::bind(&ctx))));
    scene.reg.set_component(enemy, component).unwrap();
    set_haste(&mut scene, enemy, speed);
    (scene, enemy)
}

fn set_haste(scene: &mut Scene, enemy: EntityId, speed: f32) {
    let state = scene.reg.entity_state_mut(enemy).unwrap();
    state.set(HASTE, speed);
}

/// The host's order: this tick's speeds, then the AI.
fn tick(scene: &mut Scene) {
    evaluate_weapon_speeds(&mut scene.reg);
    scene.tick();
}

/// Ticks until the hand changes, then until the raise ends.
fn switch_ticks(
    scene: &mut Scene,
    enemy: EntityId,
    mut before: impl FnMut(&mut Scene, u32),
) -> [u32; 2] {
    let mut ticks = [0; 2];
    while hand(scene, enemy) == FIRST {
        before(scene, ticks[0]);
        tick(scene);
        ticks[0] += 1;
        assert!(ticks[0] < 200, "the hand never changes");
    }
    while phase(scene, enemy).is_some() {
        tick(scene);
        ticks[1] += 1;
        assert!(ticks[1] < 200, "the raise never ends");
    }
    ticks
}

fn passes(ms: u32) -> u32 {
    crate::sim::wieldable_equip_ticks(ms, DT)
}

#[test]
fn clip_swap_ignores_speed_and_keeps_the_latched_raise() {
    // `drawn` sits at 100 ms, on the seventh tick. The lower's own timer runs
    // out before it at speed 4 and after it at speeds 1 and 0.5.
    for (speed, raise_ms) in [(1.0, 300), (4.0, 75), (0.5, 600)] {
        let (mut scene, enemy) = hasty_scene(&[("drawn", 0.1)], speed);
        let ticks = switch_ticks(&mut scene, enemy, |scene, tick| {
            // A write mid-lower waits for the next switch.
            if tick == 3 {
                set_haste(scene, enemy, 2.0);
            }
        });
        assert_eq!(ticks, [7, passes(raise_ms)], "speed {speed}");
    }
}

#[test]
fn lower_ends_on_its_timer_when_the_activity_ends() {
    // `drawn` would come long after every one of these lowers.
    for (speed, lower_ms, raise_ms) in [(1.0, 200, 300), (2.0, 100, 150), (0.5, 400, 600)] {
        let (mut scene, enemy) = hasty_scene(&[("drawn", 0.8)], speed);
        let ticks = switch_ticks(&mut scene, enemy, |scene, tick| {
            if tick == 2 {
                assert_eq!(scene.state(enemy), "draw");
                scene.enter(enemy, "rest");
                set_haste(scene, enemy, 8.0);
            }
        });
        assert_eq!(ticks, [passes(lower_ms), passes(raise_ms)], "speed {speed}");
    }
}
