//! What a player keeps as they cross a seam, and what starts over: each on the
//! frame two levels swap, and behind a loading screen.
//! See: context/lib/entity_model.md §7e (What a swap keeps)

use std::collections::BTreeMap;

use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::statuses::StatusApplier;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::data_descriptors::InventoryDescriptor;
use postretro_entities::{EntityId, SlotValue};
use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::status::parse_statuses;
use postretro_foundation::{BobParams, QuickMeleeChoice, SwayParams, TiltParams, ViewFeelParams};
use postretro_test_log_capture::LogCapture;
use postretro_ui::modal_stack::ScopeTier;
use serde_json::json;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

use super::lifecycle_commit_run_fixtures::data_script;
use super::lifecycle_hold_test_fixtures::*;
use super::lifecycle_swap_test_fixtures::*;
use super::lifecycle_test_fixtures::{descriptor, script_ctx};
use super::seam_test_fixtures::*;
use super::*;
use crate::input::PhysicalInput;

const RIFLE: &str = "keep_rifle";
const BLASTER: &str = "keep_blaster";
const CELLS: &str = "keep_cells";
const KNIFE: &str = "keep_knife";

/// How the players enter the level past the door.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    Swap,
    LoadingScreen,
}

const EACH: [By; 2] = [By::Swap, By::LoadingScreen];

fn beyond() -> postretro_level_loader::LevelWorld {
    crowd_past_the_door(&data_script(json!([])), |_| {})
}

/// The host goes through the door, with no tick on the first frame past it.
fn cross(hold: Hold, by: By) -> Hold {
    match by {
        By::Swap => {
            let mut hold = hold.with_beyond(beyond());
            hold.swap(0);
            hold
        }
        By::LoadingScreen => behind_a_loading_screen(hold),
    }
}

fn behind_a_loading_screen(mut hold: Hold) -> Hold {
    let host = local_pawn(&hold.app);
    place(&hold.app, host, INSIDE, 0.3, Vec3::new(2.0, 0.0, -1.0));
    hold.app.unload_level_crossing(Some(DOOR));
    install(&mut hold.app, DESTINATION, beyond());
    hold.play(0);
    hold
}

/// A player with a rifle, a gun that heats, one that charges, and a knife.
fn arm(app: &App) {
    let gun = |resource: serde_json::Value| {
        json!({
            "damage": 5.0, "range": 100.0, "resolution": "hitscan",
            "primary": { "trigger": "press", "recoveryMs": 400.0, "steps": [{ "kind": "shot" }] },
            "resource": resource,
        })
    };
    let weapons = [
        (
            RIFLE,
            gun(
                json!({ "kind": "ammo", "type": "rounds", "magazine": 8, "reserve": 40,
                "reloadMs": 500 }),
            ),
        ),
        (
            BLASTER,
            gun(
                json!({ "kind": "heat", "heatPerShot": 10.0, "overheatAt": 100.0,
                "coolPerSecond": 20.0 }),
            ),
        ),
        (
            CELLS,
            gun(
                json!({ "kind": "cell", "capacity": 40.0, "costPerShot": 4.0,
                "regenPerSecond": 8.0 }),
            ),
        ),
        (
            KNIFE,
            crate::frame_loop::tapped_triggers_tests::charged_blade(),
        ),
    ];
    let ctx = script_ctx(app);
    let mut data = ctx.data_registry.borrow_mut();
    for player in &mut data.entities {
        if player.movement.is_some() {
            player.inventory = Some(InventoryDescriptor {
                quick_melee: QuickMeleeChoice::Weapon(KNIFE.to_string()),
                loadout: [RIFLE, BLASTER, CELLS].map(str::to_string).to_vec(),
            });
        }
    }
    for (name, weapon) in weapons {
        let mut entity = descriptor(name);
        entity.weapon = Some(serde_json::from_value(weapon).unwrap());
        data.entities.push(entity);
    }
}

fn inventory(app: &App) -> Inventory {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let inventory = registry.get_component::<Inventory>(local_pawn(app));
    inventory.unwrap().clone()
}

fn component(app: &App, weapon: EntityId) -> WeaponComponent {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let weapon = registry.get_component::<WeaponComponent>(weapon);
    weapon.unwrap().clone()
}

/// The weapon in the hand, or the slot, `slot`.
fn held(app: &App, slot: usize) -> WeaponComponent {
    component(app, inventory(app).wieldables[slot].expect("a weapon"))
}

fn edit_held(app: &App, slot: usize, edit: impl FnOnce(&mut WeaponComponent)) {
    let mut weapon = held(app, slot);
    edit(&mut weapon);
    let ctx = script_ctx(app);
    let entity = inventory(app).wieldables[slot].unwrap();
    ctx.registry
        .borrow_mut()
        .set_component(entity, weapon)
        .unwrap();
}

fn press(hold: &mut Hold, input: PhysicalInput, down: bool) {
    let system = &mut hold.app.session.as_mut().unwrap().input_system;
    match input {
        PhysicalInput::Key(key) => system.handle_keyboard_event(key, down),
        PhysicalInput::MouseButton(button) => system.handle_mouse_button(button, down),
        _ => panic!("a key or a mouse button"),
    }
}

// The reload takes its own time from first to last, the seam in the middle of it.
#[test]
fn a_reload_ends_when_it_would_have_past_a_swap_alone() {
    let ticks_to_reload = |hold: &mut Hold, begun: u32| {
        (begun..100).find(|_| {
            hold.play(1);
            held(&hold.app, 0).magazine == 8
        })
    };
    let reloading = || {
        let mut hold = Hold::in_source(ModSet::default(), arm);
        edit_held(&hold.app, 0, |rifle| rifle.magazine = 3);
        press(&mut hold, PhysicalInput::Key(KeyCode::KeyR), true);
        hold.play(1);
        press(&mut hold, PhysicalInput::Key(KeyCode::KeyR), false);
        for _ in 0..10 {
            hold.play(1);
        }
        assert_eq!(held(&hold.app, 0).state, WieldableState::Reloading);
        hold
    };
    let undisturbed = ticks_to_reload(&mut reloading(), 0);
    assert!(undisturbed.is_some());
    for by in EACH {
        let mut hold = cross(reloading(), by);
        let took = ticks_to_reload(&mut hold, 0);
        let expected = undisturbed.filter(|_| by == By::Swap);
        assert_eq!(took, expected, "{by:?}");
        assert_eq!(
            held(&hold.app, 0).magazine,
            if took.is_some() { 8 } else { 3 }
        );
    }
}

// Each on a weapon the hand has put away, but the recovery.
#[test]
fn heat_a_cell_and_recovery_stand_where_they_stood_past_a_swap_alone() {
    for by in EACH {
        let hold = Hold::in_source(ModSet::default(), arm);
        edit_held(&hold.app, 0, |rifle| {
            rifle.cooldown_remaining_ms = 300.0;
            rifle.bloom_accumulator_degrees = 2.0;
            rifle.shells_fired = 7;
        });
        edit_held(&hold.app, 1, |blaster| {
            let heat = blaster.heat.as_mut().unwrap();
            (heat.heat, heat.overheated) = (60.0, true);
        });
        edit_held(&hold.app, 2, |cells| {
            cells.cell.as_mut().unwrap().charge = 7.0
        });
        let left = [0, 1, 2].map(|slot| held(&hold.app, slot));
        let before = inventory(&hold.app).wieldables;

        let hold = cross(hold, by);
        let arrived = [0, 1, 2].map(|slot| held(&hold.app, slot));
        assert_ne!(inventory(&hold.app).wieldables, before, "other entities");
        match by {
            By::Swap => assert_eq!(arrived, left),
            By::LoadingScreen => {
                assert_eq!(arrived[0].cooldown_remaining_ms, 0.0);
                assert_eq!(arrived[0].bloom_accumulator_degrees, 0.0);
                let heat = arrived[1].heat.unwrap();
                assert_eq!((heat.heat, heat.overheated), (0.0, false));
                assert_eq!(arrived[2].cell.unwrap().charge, 40.0);
            }
        }
    }
}

// A switch is the inventory's, which arrives with none: what is in the hand is up.
#[test]
fn a_weapon_switch_ends_with_the_level_either_way() {
    for by in EACH {
        let hold = Hold::in_source(ModSet::default(), arm);
        edit_held(&hold.app, 0, |rifle| {
            rifle.state = WieldableState::Lowering;
            (rifle.state_total_ms, rifle.state_remaining_ms) = (400, 200);
        });
        let ctx = script_ctx(&hold.app);
        let mut switching = inventory(&hold.app);
        switching.begin_switch(1, 200);
        let pawn = local_pawn(&hold.app);
        ctx.registry
            .borrow_mut()
            .set_component(pawn, switching)
            .unwrap();

        let hold = cross(hold, by);
        let arrived = inventory(&hold.app);
        assert_eq!((arrived.active_slot, arrived.switch_target), (0, None));
        assert_eq!(held(&hold.app, 0).state, WieldableState::Idle, "{by:?}");
    }
}

// The swing is the new pawn's, which each tick of it asks.
#[test]
fn a_swing_lands_on_past_a_swap_alone() {
    use crate::frame_loop::tapped_triggers_tests::{run_frame, tap};
    use crate::input::Action;

    let knife = |app: &App| component(app, inventory(app).own_quick_melee.expect("a knife"));
    for by in EACH {
        let mut hold = Hold::in_source(ModSet::default(), arm);
        tap(&mut hold.app, Action::QuickMelee, 1);
        for _ in 0..3 {
            run_frame(&mut hold.app, &[], 1);
        }
        let swing = knife(&hold.app).state.activation_cursor().expect("a swing");
        let mut hold = cross(hold, by);
        let past = knife(&hold.app).state.activation_cursor();
        match by {
            By::Swap => {
                let past = past.expect("it goes on");
                assert_eq!(past.pawn, local_pawn(&hold.app).to_raw());
                assert_eq!((past.token, past.due_tick), (swing.token, swing.due_tick));
            }
            By::LoadingScreen => assert!(past.is_none()),
        }
        for _ in 0..40 {
            run_frame(&mut hold.app, &[], 1);
        }
        let ended = knife(&hold.app);
        assert!(ended.state.activation_cursor().is_none(), "it ends");
        let landed = (by == By::Swap).then_some(swing.token);
        assert_eq!(ended.finished_strike, landed, "{by:?}");
    }
}

// Pressed before the seam and never let go of, the trigger still fires.
#[test]
fn a_held_trigger_needs_a_new_press_behind_a_loading_screen_alone() {
    for by in EACH {
        let mut hold = Hold::in_source(ModSet::default(), |app| {
            arm(app);
            let ctx = script_ctx(app);
            let mut data = ctx.data_registry.borrow_mut();
            let rifle = data.entities.iter_mut();
            let rifle = rifle.filter(|it| it.canonical_name.as_deref() == Some(RIFLE));
            for rifle in rifle {
                let primary = &mut rifle.weapon.as_mut().unwrap().primary;
                primary.trigger = postretro_foundation::ActivationTrigger::Hold;
            }
        });
        press(
            &mut hold,
            PhysicalInput::MouseButton(MouseButton::Left),
            true,
        );
        hold.play(1);
        assert_eq!(held(&hold.app, 0).magazine, 7);
        let mut hold = cross(hold, by);
        for _ in 0..30 {
            hold.play(1);
        }
        let fired = held(&hold.app, 0).magazine < 7;
        assert_eq!(fired, by == By::Swap, "{by:?}");
    }
}

// Over before any tick saw it, a tap is the first tick's to act on.
#[test]
fn a_tap_between_ticks_fires_past_a_swap_alone() {
    let fire = PhysicalInput::MouseButton(MouseButton::Left);
    for by in EACH {
        let mut hold = Hold::in_source(ModSet::default(), arm);
        press(&mut hold, fire, true);
        hold.play(0);
        press(&mut hold, fire, false);
        hold.play(0);
        assert_eq!(held(&hold.app, 0).magazine, 8);
        let mut hold = cross(hold, by);
        hold.play(1);
        let left = if by == By::Swap { 7 } else { 8 };
        assert_eq!(held(&hold.app, 0).magazine, left, "{by:?}");
    }
}

// What a weapon is shown doing names the pawn and the weapon, and so their heirs.
#[test]
fn a_weapons_clips_and_glow_go_on_past_a_swap_alone() {
    for by in EACH {
        let mut hold = Hold::in_source(ModSet::default(), arm);
        for _ in 0..5 {
            hold.play(1);
        }
        let pawn = local_pawn(&hold.app);
        let presentation = &mut hold.app.presentation;
        let (watched, tick) = presentation.weapon_actions.watching();
        assert_eq!(watched, Some(pawn));
        assert!(tick >= 5.0);
        let now = presentation.anim_time;
        presentation.model_glow.warm_by_hand(pawn, now);

        let hold = cross(hold, by);
        let heir = local_pawn(&hold.app);
        assert_ne!(heir, pawn);
        let presentation = &hold.app.presentation;
        let (watched, now) = presentation.weapon_actions.watching();
        let warm = presentation.model_glow.warm_holders();
        match by {
            By::Swap => {
                assert_eq!((watched, now), (Some(heir), tick));
                assert_eq!(warm, [heir]);
            }
            By::LoadingScreen => {
                assert!(now < tick);
                assert!(warm.is_empty());
            }
        }
    }
}

fn health(app: &App) -> f32 {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let health = registry.get_component::<HealthComponent>(local_pawn(app));
    health.unwrap().current
}

fn set_health(app: &App, current: f32) {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let pawn = registry.local_player_pawn().unwrap();
    let mut health = registry
        .get_component::<HealthComponent>(pawn)
        .unwrap()
        .clone();
    health.current = current;
    registry.set_component(pawn, health).unwrap();
}

// The burn ticks on the beat it began on, and ends when it would have.
#[test]
fn a_burn_goes_on_past_a_swap_alone_and_health_crosses_both_ways() {
    let burning = || {
        let hold = Hold::in_source(ModSet::default(), |_| ());
        let ctx = script_ctx(&hold.app);
        let mut registry = ctx.registry.borrow_mut();
        let burn = json!([{ "kind": "status", "name": "burning", "damage": 4, "tickMs": 200,
            "durationMs": 1000 }]);
        registry.set_defense_vocabulary(std::sync::Arc::new(DefenseVocabulary {
            statuses: parse_statuses(Some(&burn), |_| None).unwrap(),
            ..Default::default()
        }));
        let pawn = registry.local_player_pawn().unwrap();
        let source = registry.intern_status_source("weapon.torch");
        registry.set_status_applications_immediate(true);
        registry.apply_status(pawn, 0, StatusApplier::Source(source), source, None);
        registry.set_status_applications_immediate(false);
        drop(registry);
        set_health(&hold.app, 60.0);
        hold
    };
    let watch = |hold: &mut Hold| -> Vec<f32> {
        (0..90)
            .map(|_| {
                hold.play(1);
                health(&hold.app)
            })
            .collect()
    };
    let begin = || {
        let mut hold = burning();
        for _ in 0..20 {
            hold.play(1);
        }
        hold
    };
    let stayed = watch(&mut begin());
    assert_eq!(stayed.last(), Some(&40.0), "five ticks of 4");
    for by in EACH {
        let hold = begin();
        let left = health(&hold.app);
        assert!(left < 60.0 && left > 40.0);
        let mut hold = cross(hold, by);
        assert_eq!(health(&hold.app), left, "{by:?}");
        let expected = match by {
            By::Swap => stayed.clone(),
            By::LoadingScreen => vec![left; stayed.len()],
        };
        assert_eq!(watch(&mut hold), expected, "{by:?}");
    }
}

fn swaying(app: &App) {
    let ctx = script_ctx(app);
    let mut data = ctx.data_registry.borrow_mut();
    for player in &mut data.entities {
        if let Some(movement) = player.movement.as_mut() {
            movement.view_feel = Some(ViewFeelParams {
                bob: Some(BobParams {
                    vertical_frequency: 1.0,
                    lateral_frequency: 0.5,
                    vertical_amplitude: 0.05,
                    lateral_amplitude: 0.05,
                    speed_threshold: 0.1,
                    grounded_only: false,
                }),
                tilt: Some(TiltParams {
                    max_angle: 8.0,
                    speed_reference: 2.0,
                    tension: 4.0,
                    grounded_only: false,
                }),
                sway: Some(SwayParams {
                    amplitude: 1.0,
                    frequency: 0.7,
                    speed_scale: 0.5,
                    grounded_only: false,
                }),
                impulse: None,
                pose: None,
            });
        }
    }
}

fn slot(app: &App, name: &str) -> Option<SlotValue> {
    let ctx = script_ctx(app);
    let slots = ctx.slot_table.borrow();
    slots.get(name).expect("a slot").value.clone()
}

const EFFECTS: [&str; 3] = ["screen.flash", "screen.vignette", "screen.shake"];

// One frame past the seam the view is where it would be had the player stayed.
#[test]
fn the_view_sways_and_shakes_on_past_a_swap_alone() {
    let strafing = || {
        let mut hold = Hold::in_source(ModSet::default(), swaying);
        press(&mut hold, PhysicalInput::Key(KeyCode::KeyD), true);
        for _ in 0..12 {
            hold.play(1);
        }
        let scripting = &mut hold.app.session.as_mut().unwrap().scripting;
        scripting.flash_decay.start([1.0, 0.0, 0.0, 1.0], 900.0);
        scripting
            .vignette_decay
            .start([0.0, 0.0, 1.0], 1.0, 100.0, 900.0);
        scripting.shake_decay.start(12.0, 900.0, None);
        hold.play(1);
        let host = local_pawn(&hold.app);
        place(&hold.app, host, INSIDE, 0.3, Vec3::new(2.0, 0.0, -1.0));
        hold
    };
    let shown = |hold: &Hold| {
        (
            hold.app.view_feel_state,
            EFFECTS.map(|effect| slot(&hold.app, effect)),
        )
    };
    let mut stayed = strafing();
    let before = shown(&stayed);
    stayed.play(0);
    let stayed = shown(&stayed);
    assert_ne!(stayed, before, "all of it under way");

    let swapped = cross(strafing(), By::Swap);
    assert_eq!(
        swapped.app.view_feel_followed_pawn,
        Some(local_pawn(&swapped.app))
    );
    assert_eq!(shown(&swapped), stayed);

    let loaded = cross(strafing(), By::LoadingScreen);
    let (state, effects) = shown(&loaded);
    assert!(state.sway_clock < stayed.0.sway_clock);
    assert!(state.tilt_roll.abs() < stayed.0.tilt_roll.abs());
    for (effect, stayed) in effects.iter().zip(&stayed.1) {
        assert_ne!(effect, stayed);
    }
}

// The swap frame may owe no tick: it draws the eye between the last two, and the
// one before the arrival lies as far behind it as in the level left.
#[test]
fn the_eye_travels_on_past_a_swap_by_the_way_the_seam_turns_it() {
    let mut app = door_app();
    let went = Vec3::new(0.05, 0.0, -0.02);
    let eye = app.camera.position;
    use crate::frame_timing::InterpolableState;
    app.frame_timing
        .push_state(InterpolableState::new(eye - went));
    app.frame_timing.push_state(InterpolableState::new(eye));
    assert!(app.swap_through_seam(DOOR));
    let timing = &app.frame_timing;
    let turned = glam::Quat::from_rotation_y(DESTINATION_YAW) * went;
    let travelled = timing.current_state.position - timing.previous_state.position;
    assert!(travelled.distance(turned) < 1e-4, "{travelled}");
    assert_eq!(timing.current_state.position, app.camera.position);

    // A start is somewhere else: nothing leads up to it.
    let mut app = door_app();
    place(&app, local_pawn(&app), OUTSIDE, 0.0, Vec3::ZERO);
    app.frame_timing
        .push_state(InterpolableState::new(eye - went));
    app.frame_timing.push_state(InterpolableState::new(eye));
    assert!(app.swap_through_seam(DOOR));
    let timing = &app.frame_timing;
    assert_eq!(
        timing.previous_state.position,
        timing.current_state.position
    );
}

/// What a mod's cells hold.
fn cells(app: &App) -> BTreeMap<String, String> {
    let session = app.session.as_ref().unwrap();
    let snapshot = session.presentation_cells.snapshot();
    [(String::from("cells"), format!("{snapshot:?}"))].into()
}

#[test]
fn a_mods_cells_keep_their_values_past_a_swap_alone() {
    for by in EACH {
        let mut hold = Hold::in_source(ModSet::default(), |_| ());
        let empty = cells(&hold.app);
        let store = &mut hold.app.session.as_mut().unwrap().presentation_cells;
        store.write("hud".into(), "tab".into(), SlotValue::Number(3.0));
        let written = cells(&hold.app);
        assert_ne!(written, empty);
        let hold = cross(hold, by);
        let expected = if by == By::Swap { &written } else { &empty };
        assert_eq!(&cells(&hold.app), expected, "{by:?}");
    }
}

// Changed after the last frame looked, a value is still seen to cross.
#[test]
fn a_crossing_made_just_before_a_swap_fires_past_it_alone() {
    for by in EACH {
        let mod_set = ModSet {
            reactions: vec![note("crossed")],
            crossings: vec![crossing_the_alarm(&["crossed"])],
            ..Default::default()
        };
        let mut hold = Hold::in_source(mod_set, |_| ());
        assert!(hold.play(1).is_empty());
        hold.alarm(true);
        let heard = match by {
            By::Swap => hold.with_beyond(beyond()).swap(1),
            By::LoadingScreen => behind_a_loading_screen(hold).play(1),
        };
        let expected: &[&str] = if by == By::Swap { &["crossed"] } else { &[] };
        assert_eq!(heard, expected, "{by:?}");
    }
}

/// `connected` and `inPlay`, and what the first player's row says.
fn roster(app: &App) -> [Option<SlotValue>; 4] {
    [
        "session.playerCounts.connected",
        "session.playerCounts.inPlay",
        "session.players.0.present",
        "session.players.0.status",
    ]
    .map(|name| slot(app, name))
}

// Read as a script on the swap frame reads it, before any tick; between a level and
// its loading screen there is no session level, and it reads none.
#[test]
fn the_roster_never_empties_on_a_swap() {
    let mut hold = Hold::in_source(ModSet::default(), |_| ());
    hold.play(1);
    let playing = roster(&hold.app);
    assert_eq!(playing[1], Some(SlotValue::Number(1.0)));
    let mut hold = hold.with_beyond(beyond());
    hold.swap(0);
    assert_eq!(roster(&hold.app), playing);
    hold.finish(1);
    assert_eq!(roster(&hold.app), playing);

    // One who was down arrives on their feet, and reads so from that frame.
    let mut hold = Hold::in_source(ModSet::default(), |_| ());
    hold.play(1);
    let down = [local_pawn(&hold.app)];
    let ctx = script_ctx(&hold.app);
    let session = hold.app.session.as_mut().unwrap();
    session.session_players.publish_tick(
        session.seat_table.as_mut(),
        &ctx.registry.borrow(),
        crate::netcode::session_players::CapturedPawns {
            captured: &down,
            counted: &[],
        },
        &mut ctx.slot_table.borrow_mut(),
    );
    assert_ne!(roster(&hold.app), playing);
    let mut hold = cross(hold, By::Swap);
    assert_eq!(roster(&hold.app), playing);

    hold.app.unload_level_crossing(Some(DOOR));
    let gone = roster(&hold.app);
    assert_eq!(gone[1], Some(SlotValue::Number(0.0)));
    assert_eq!(gone[2], Some(SlotValue::Boolean(false)));
}

const OTHER_TREES: &str = "UI trees are not those";

/// Register `name` at `tier`, as a manifest does.
fn show(app: &mut App, name: &str, tier: ScopeTier) {
    let tree = serde_json::from_value(json!({
        "anchor": "topLeft", "offset": [0.0, 0.0],
        "root": { "kind": "text", "content": name, "fontSize": 12.0, "color": [1.0, 1.0, 1.0, 1.0] },
    }))
    .unwrap();
    let stack = &mut app.session.as_mut().unwrap().modal_stack;
    let tree = postretro_scripting_core::data_descriptors::RegisteredUiTree {
        name: name.into(),
        tree,
        always_on: false,
        hide_below: false,
    };
    stack.register_script_trees([tree], tier);
}

fn trees(app: &App, tier: ScopeTier) -> Vec<String> {
    let stack = &app.session.as_ref().unwrap().modal_stack;
    stack.tree_names(tier).map(str::to_owned).collect()
}

#[test]
fn a_mods_trees_stay_up_and_a_levels_go_either_way() {
    for by in EACH {
        let mut hold = Hold::in_source(ModSet::default(), |_| ());
        show(&mut hold.app, "hud", ScopeTier::Mod);
        show(&mut hold.app, "objective", ScopeTier::Level);
        let log = LogCapture::start();
        let mut hold = cross(hold, by);
        if by == By::Swap {
            log.assert_not_logged(log::Level::Warn, OTHER_TREES);
            hold.finish(1);
            log.assert_logged_once(log::Level::Warn, OTHER_TREES);
        }
        log.assert_not_logged(log::Level::Error, "UI");
        assert_eq!(trees(&hold.app, ScopeTier::Mod), ["hud"]);
        assert!(trees(&hold.app, ScopeTier::Level).is_empty(), "{by:?}");
        if by == By::LoadingScreen {
            log.assert_not_logged(log::Level::Warn, OTHER_TREES);
        }
    }

    // Two levels with none say nothing.
    let log = LogCapture::start();
    let mut hold = cross(Hold::in_source(ModSet::default(), |_| ()), By::Swap);
    hold.finish(1);
    log.assert_not_logged(log::Level::Warn, OTHER_TREES);
}

// What sounds inside the door plays on past it, where the door puts that spot.
#[test]
fn a_sound_inside_the_door_goes_on_where_the_door_puts_it() {
    let app = door_app();
    let mapping = app.mapping_through(DOOR).expect("a door on both sides");
    let landed = mapping.point(SOURCE_LANDMARK);
    assert!(landed.distance(DESTINATION_LANDMARK) < 1e-4);
    let beside = mapping.point(SOURCE_LANDMARK + Vec3::X);
    let turned = glam::Quat::from_rotation_y(DESTINATION_YAW) * Vec3::X;
    assert!(beside.distance(DESTINATION_LANDMARK + turned) < 1e-4);

    let inside = crate::seam_carry::points_inside(&app.seam_stage, DOOR);
    assert!(inside(INSIDE));
    assert!(!inside(OUTSIDE));
    let nowhere = crate::seam_carry::points_inside(&app.seam_stage, "hatch");
    assert!(!nowhere(INSIDE));
}
