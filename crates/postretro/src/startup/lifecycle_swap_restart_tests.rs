//! Nothing of the host's own player starts over on a swap: a weapon switch, a menu's
//! hold on input, an eye under water, the timers of movement. All of it does behind
//! a loading screen, and for a player who was dead or down.
//! See: context/lib/entity_model.md §7e (What a swap keeps)

use postretro_entities::components::statuses::StatusApplier;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{LifeStatesDescriptor, SlotValue};
use postretro_foundation::defense::DefenseVocabulary;
use postretro_foundation::status::parse_statuses;
use postretro_foundation::{
    BoolOrIr, DashParams, FluidDescriptor, FluidRegistry, GroundRef, ImmersionComponent,
    LifeStateProfile, MovementState, NumberOrIr, PlayerMovementComponent, SwimParams,
};
use postretro_level_format::environment_volumes::EnvironmentVolumeRecord;
use postretro_ui::descriptor::CaptureMode;
use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::tree::{FocusRect, FocusRectList, NodeInteraction};
use serde_json::json;
use winit::event::MouseButton;
use winit::keyboard::KeyCode;

use super::lifecycle_hold_test_fixtures::*;
use super::lifecycle_swap_keep_fixtures::*;
use super::lifecycle_swap_test_fixtures::*;
use super::lifecycle_test_fixtures::{level_world, script_ctx};
use super::seam_test_fixtures::*;
use super::*;
use crate::input::UiIntentPayload;
use crate::input::{Action, InputFocus, InputMode, NavIntent, PhysicalInput, UiCaptureMode};
use crate::scripting_systems::input_mode::ModeSignal;

const FIRE: PhysicalInput = PhysicalInput::MouseButton(MouseButton::Left);

fn tap_key(hold: &mut Hold, key: KeyCode) {
    press(hold, PhysicalInput::Key(key), true);
    hold.play(0);
    press(hold, PhysicalInput::Key(key), false);
}

// ---- A weapon switch

/// A player whose weapons take 200 ms down and 300 ms up.
fn slow_hands() -> Hold {
    Hold::in_source(ModSet::default(), |app| {
        arm(app);
        let ctx = script_ctx(app);
        let mut data = ctx.data_registry.borrow_mut();
        for weapon in data.entities.iter_mut().filter_map(|it| it.weapon.as_mut()) {
            (weapon.lower_ms, weapon.raise_ms) = (200, 300);
        }
    })
}

/// What a switch is doing, and how far down it holds the weapon in view.
#[derive(Debug, Clone, PartialEq)]
struct Switching {
    in_hand: usize,
    going_to: Option<usize>,
    from: Option<usize>,
    raise_ms: Option<u32>,
    states: [WieldableState; 3],
    left_ms: [u32; 3],
    lowered: f32,
    next_pick: Option<usize>,
}

fn switching(hold: &Hold) -> Switching {
    let app = &hold.app;
    let it = inventory(app);
    let weapons = [0, 1, 2].map(|slot| held(app, slot));
    let latch = &app.session.as_ref().unwrap().gameplay_input_latch;
    Switching {
        in_hand: it.active_slot,
        going_to: it.switch_target,
        from: it.switch_origin,
        raise_ms: it.switch_raise_ms,
        states: weapons.each_ref().map(|weapon| weapon.state),
        left_ms: weapons.each_ref().map(|weapon| weapon.state_remaining_ms),
        lowered: app.presentation.viewmodel_motion.lowered_weight(),
        next_pick: latch.wieldable_selection().cursor_slot(),
    }
}

/// `frames` more frames of one tick, and what the switch did over them.
fn watch_switch(hold: &mut Hold, frames: usize) -> Vec<Switching> {
    let mut seen = Vec::new();
    for _ in 0..frames {
        hold.play(1);
        seen.push(switching(hold));
    }
    seen
}

// The same frame for frame as had the player stayed, the seam's own frame included:
// while the old weapon goes down, while the new one comes up, and with another pick
// made that no tick has seen.
#[test]
fn a_weapon_switch_goes_on_past_a_swap_alone() {
    for (ticks, then_pick) in [(6, None), (20, None), (6, Some(KeyCode::Digit3))] {
        let under_way = || {
            let mut hold = slow_hands();
            tap_key(&mut hold, KeyCode::Digit2);
            for _ in 0..ticks {
                hold.play(1);
            }
            if let Some(key) = then_pick {
                tap_key(&mut hold, key);
            }
            hold
        };
        let mut stayed = under_way();
        let before = switching(&stayed);
        let lowering = ticks == 6;
        assert_eq!(before.in_hand, usize::from(!lowering));
        assert_eq!(before.going_to, lowering.then_some(1));
        let state = if lowering {
            WieldableState::Lowering
        } else {
            WieldableState::Raising
        };
        assert_eq!(before.states[before.in_hand], state);
        assert!(before.lowered > 0.1 && before.lowered < 1.0, "{before:?}");
        stayed.play(0);
        let on_the_frame = switching(&stayed);
        let after = watch_switch(&mut stayed, 60);
        let ends_in = if then_pick.is_some() { 2 } else { 1 };
        assert_eq!(after.last().unwrap().in_hand, ends_in);

        let mut swapped = cross(under_way(), By::Swap);
        assert_eq!(switching(&swapped), on_the_frame, "the seam's own frame");
        assert_eq!(watch_switch(&mut swapped, 60), after);

        let mut loaded = cross(under_way(), By::LoadingScreen);
        let arrived = switching(&loaded);
        assert_eq!(arrived.going_to, None);
        assert_eq!(arrived.states, [WieldableState::Idle; 3]);
        assert_eq!(arrived.lowered, 0.0);
        let after = watch_switch(&mut loaded, 60);
        let in_hand = |seen: &Switching| seen.in_hand == arrived.in_hand;
        assert!(after.iter().all(in_hand), "the pick went too");
    }
}

// The knife waits for the weapon coming up, swings once, and hands back.
#[test]
fn a_quick_swing_asked_for_in_a_switch_comes_past_a_swap() {
    use crate::frame_loop::tapped_triggers_tests::{run_frame, tap};

    let mut runs = [false, true].map(|swaps| {
        let mut hold = slow_hands();
        tap_key(&mut hold, KeyCode::Digit2);
        for _ in 0..20 {
            hold.play(1);
        }
        tap(&mut hold.app, Action::QuickMelee, 1);
        for _ in 0..3 {
            run_frame(&mut hold.app, &[], 1);
        }
        let mut hold = if swaps { cross(hold, By::Swap) } else { hold };
        (0..60)
            .map(|_| {
                run_frame(&mut hold.app, &[], 1);
                let knife = inventory(&hold.app).own_quick_melee.expect("a knife");
                let knife = component(&hold.app, knife);
                let seen = switching(&hold);
                let swings = knife.state.activation_cursor().is_some();
                (seen.in_hand, seen.states[1], seen.left_ms[1], swings)
            })
            .collect::<Vec<_>>()
    });
    let swings: Vec<_> = runs[0].iter().map(|seen| seen.3).collect();
    let starts = swings.windows(2).filter(|pair| !pair[0] && pair[1]).count();
    assert_eq!((swings[0], starts, swings[59]), (false, 1, false));
    let swapped = std::mem::take(&mut runs[1]);
    assert_eq!(swapped, runs[0]);
}

// ---- Input mode

/// What holds input, what the cursor shows by, and where keys go.
fn hold_on_input(app: &App) -> (InputFocus, InputMode, UiCaptureMode) {
    let session = app.session.as_ref().unwrap();
    (
        session.input_focus,
        session.ui_input_mode,
        session.ui_dispatch.mode(),
    )
}

const BY_MOUSE: (InputFocus, InputMode, UiCaptureMode) =
    (InputFocus::Menu, InputMode::Pointer, UiCaptureMode::Capture);

/// A player with a gun, and a menu open at `tier` that the mouse moves over.
fn over_a_menu(tier: ScopeTier) -> Hold {
    let mod_set = ModSet {
        reactions: vec![note("pressed")],
        ..Default::default()
    };
    let mut hold = Hold::in_source(mod_set, arm);
    open_menu(&mut hold.app, "menu", tier);
    for _ in 0..10 {
        hold.app.record_mode_signal(ModeSignal::MouseMotion);
        hold.play(1);
    }
    assert_eq!(hold_on_input(&hold.app), BY_MOUSE);
    hold
}

/// The button the last frame drew in the menu.
fn draw_a_button(app: &mut App) {
    app.session.as_mut().unwrap().ui_focus_rects = Some(FocusRectList {
        rects: vec![FocusRect {
            id: "button".to_string(),
            rect: [0.0, 0.0, 100.0, 20.0],
            z: 0,
            group: None,
            neighbors: Default::default(),
            interaction: Some(NodeInteraction::Button {
                on_press: "pressed".to_string(),
                repeat_on_hold: None,
            }),
            selected: None,
            checked: None,
            disabled: false,
            tablist: None,
            clip: None,
        }],
        ..Default::default()
    });
}

#[test]
fn a_mods_menu_keeps_its_cursor_and_its_hold_on_input_past_a_swap() {
    let mut hold = over_a_menu(ScopeTier::Mod);
    draw_a_button(&mut hold.app);
    press(&mut hold, FIRE, true);
    // Pressed after the last frame before the seam: the menu's, one frame on.
    let dispatch = &mut hold.app.session.as_mut().unwrap().ui_dispatch;
    dispatch.dispatch_event(Some(UiIntentPayload::Nav(NavIntent::Confirm)));

    let mut hold = hold.with_beyond(beyond());
    let mut heard = hold.swap(1);
    assert_eq!(hold_on_input(&hold.app), BY_MOUSE, "the seam's own frame");
    assert!(heard.is_empty());
    for _ in 0..5 {
        heard.extend(hold.play(1));
        assert_eq!(hold_on_input(&hold.app), BY_MOUSE);
    }
    assert_eq!(heard, ["pressed"], "once");
    assert_eq!(held(&hold.app, 0).magazine, 8, "the menu had the trigger");

    // Closed, it gives input back, and a button it held needs a new press.
    hold.app.session.as_mut().unwrap().modal_stack.pop();
    for _ in 0..5 {
        hold.play(1);
    }
    assert_eq!(hold_on_input(&hold.app).0, InputFocus::Gameplay);
    assert_eq!(held(&hold.app, 0).magazine, 8);
    press(&mut hold, FIRE, false);
    press(&mut hold, FIRE, true);
    hold.play(1);
    assert_eq!(held(&hold.app, 0).magazine, 7);

    // Behind a loading screen the mode starts over.
    let mut hold = cross(over_a_menu(ScopeTier::Mod), By::LoadingScreen);
    hold.play(1);
    assert_eq!(hold_on_input(&hold.app).1, InputMode::Focus);
}

// No menu is left to hold the player still, and what they held over it does nothing.
#[test]
fn a_levels_menu_lets_go_of_input_as_it_goes_with_its_level() {
    for by in EACH {
        let mut hold = over_a_menu(ScopeTier::Level);
        press(&mut hold, FIRE, true);
        let mut hold = cross(hold, by);
        let stack = &hold.app.session.as_ref().unwrap().modal_stack;
        assert_eq!(stack.top_capture_mode(), CaptureMode::Passthrough);
        let (focus, _, keys) = hold_on_input(&hold.app);
        assert_eq!(focus, InputFocus::Gameplay, "{by:?}");
        assert_eq!(keys, UiCaptureMode::Passthrough, "{by:?}");
        for _ in 0..5 {
            hold.play(1);
        }
        assert_eq!(held(&hold.app, 0).magazine, 8, "{by:?}: it does not stick");
        press(&mut hold, FIRE, false);
        press(&mut hold, FIRE, true);
        hold.play(1);
        assert_eq!(held(&hold.app, 0).magazine, 7, "{by:?}");
    }
}

// ---- Under water

const WATER: [f32; 4] = [0.1, 0.3, 0.4, 0.5];
const SLUDGE: [f32; 4] = [0.3, 0.2, 0.1, 0.6];

fn fluid(name: &str, view_tint: [f32; 4], muffle: f32) -> FluidDescriptor {
    FluidDescriptor {
        name: name.to_string(),
        viscosity: 2.0,
        view_tint,
        muffle,
        surface_opacity: 0.6,
        surface_reflectivity: 1.0,
        enter_sound: None,
        exit_sound: None,
        fog_distance: None,
        fog_color: None,
        wave_period: None,
        wave_amplitude: 8.0,
        wave_length: [64.0, 80.0],
        status: None,
    }
}

/// `world` full of `fluid` from end to end, or dry.
fn filled(
    mut world: postretro_level_loader::LevelWorld,
    fluid: Option<&str>,
) -> postretro_level_loader::LevelWorld {
    let everywhere = |fluid: &str| EnvironmentVolumeRecord {
        source_entity: 1,
        priority: 0,
        gravity: None,
        push: None,
        fluid: fluid.to_string(),
        brushes: vec![box_brush(Vec3::splat(-500.0), Vec3::splat(500.0))],
        surface_faces: Vec::new(),
    };
    world.environment_volumes.volumes = fluid.map(everywhere).into_iter().collect();
    world
}

/// A swimmer in a mod with water and sludge, the level about them filled with `fluid`.
fn in_a_level_of(fluid_here: Option<&str>) -> Hold {
    let mut hold = Hold::in_source(ModSet::default(), |app| {
        let ctx = script_ctx(app);
        let mut data = ctx.data_registry.borrow_mut();
        let fluids = [fluid("water", WATER, 0.8), fluid("sludge", SLUDGE, 0.4)];
        data.fluids = FluidRegistry::from_declarations("test", fluids.map(Ok));
        able(&mut data.entities);
    });
    let here = filled(level_world("here", 1), fluid_here);
    hold.app.install_environment_volumes(&here);
    for _ in 0..30 {
        hold.play(1);
    }
    hold
}

fn cross_into(mut hold: Hold, fluid: Option<&str>, by: By) -> Hold {
    let beyond = filled(beyond(), fluid);
    match by {
        By::Swap => {
            let mut hold = hold.with_beyond(beyond);
            hold.swap(0);
            hold
        }
        By::LoadingScreen => {
            hold.load(beyond);
            hold.play(0);
            hold
        }
    }
}

fn under(hold: &Hold) -> ([f32; 4], f32, f32) {
    let eye = &hold.app.presentation.fluid_eye;
    (eye.tint(), eye.muffle(), eye.fog_weight())
}

#[test]
fn an_eye_under_water_on_both_sides_sees_and_hears_no_seam() {
    let mut submerged = in_a_level_of(Some("water"));
    assert_eq!(under(&submerged), (WATER, 0.8, 0.0));
    let eye = &mut submerged.app.presentation.fluid_eye;
    assert_eq!(eye.take_muffle_change(), Some(0.8));
    let mut hold = cross_into(submerged, Some("water"), By::Swap);
    assert_eq!(under(&hold), (WATER, 0.8, 0.0), "the seam's own frame");
    for _ in 0..30 {
        hold.play(1);
        assert_eq!(under(&hold), (WATER, 0.8, 0.0));
        let eye = &mut hold.app.presentation.fluid_eye;
        assert_eq!(eye.take_muffle_change(), None, "nothing for audio to do");
    }

    // The fluid is the next level's own, with no way out between them.
    let mut hold = cross_into(in_a_level_of(Some("water")), Some("sludge"), By::Swap);
    for _ in 0..30 {
        assert_eq!(under(&hold), (SLUDGE, 0.4, 0.0));
        hold.play(1);
    }

    let mut hold = cross_into(
        in_a_level_of(Some("water")),
        Some("water"),
        By::LoadingScreen,
    );
    let first = under(&hold).0[3];
    assert!(first < 0.1, "a loading screen starts it over: {first}");
    hold.play(1);
    let tint = under(&hold).0[3];
    assert!(tint > first && tint < WATER[3], "{tint}");
}

#[test]
fn water_on_one_side_of_a_seam_eases_from_where_it_stood() {
    for (here, there) in [(Some("water"), None), (None, Some("water"))] {
        let left = in_a_level_of(here);
        let mut last = under(&left).0[3];
        let mut hold = cross_into(left, there, By::Swap);
        // A quarter of a second from end to end, a frame here up to a tick and a half.
        let step = 1.5 * WATER[3] / 15.0 + 1e-4;
        for frame in 0..20 {
            // The first is the seam's own.
            if frame > 0 {
                hold.play(1);
            }
            let tint = under(&hold).0[3];
            assert!((tint - last).abs() <= step, "{last} then {tint}");
            last = tint;
        }
        let settled = there.map_or(0.0, |_| WATER[3]);
        assert!(
            (last - settled).abs() < 1e-5,
            "{here:?} to {there:?}: {last}"
        );
    }
}

// ---- Movement

/// A player who dashes, jumps again in the air, and swims.
fn able(entities: &mut [postretro_entities::EntityTypeDescriptor]) {
    for class in entities.iter_mut().filter_map(|it| it.movement.as_mut()) {
        class.air.jumps = 2;
        class.dash = Some(DashParams {
            boost_speed: NumberOrIr::Literal(12.0),
            momentum_retention: NumberOrIr::Literal(0.5),
            steer_control: NumberOrIr::Literal(0.2),
            dash_drag: NumberOrIr::Literal(20.0),
            cooldown_ms: NumberOrIr::Literal(900.0),
            air_dashes: 3,
            preserve_vertical: BoolOrIr::Literal(false),
        });
        class.swim = Some(SwimParams {
            speed: 4.0,
            accel: 10.0,
            sink_speed: 0.5,
            enter_depth: 0.6,
            exit_depth: 0.4,
            fluid_jump_velocity: None,
        });
    }
}

fn movement(app: &App) -> PlayerMovementComponent {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let movement = registry.get_component::<PlayerMovementComponent>(local_pawn(app));
    movement.unwrap().clone()
}

fn edit_movement(app: &App, edit: impl FnOnce(&mut PlayerMovementComponent)) {
    let mut movement = movement(app);
    edit(&mut movement);
    let ctx = script_ctx(app);
    let pawn = local_pawn(app);
    let mut registry = ctx.registry.borrow_mut();
    registry.set_component(pawn, movement).unwrap();
}

/// Dash cooldown, air dashes, air jumps, coyote, buffer, ticks in the air, jump spent.
type Timers = (f32, u32, u32, f32, f32, u32, bool);

fn timers(app: &App) -> Timers {
    let it = movement(app);
    (
        it.dash_cooldown_ms,
        it.air_dashes_remaining,
        it.air_jumps_remaining,
        it.coyote_timer_ms,
        it.jump_buffer_timer_ms,
        it.air_ticks,
        it.jump_spent,
    )
}

/// In the air part-way through each.
fn in_a_leap() -> Hold {
    let hold = Hold::in_source(ModSet::default(), |app| {
        able(&mut script_ctx(app).data_registry.borrow_mut().entities);
    });
    edit_movement(&hold.app, |it| {
        it.ground = GroundRef::Airborne;
        it.dash_cooldown_ms = 700.0;
        (it.air_dashes_remaining, it.air_jumps_remaining) = (1, 0);
        (it.coyote_timer_ms, it.jump_buffer_timer_ms) = (50.0, 90.0);
        (it.air_ticks, it.jump_spent) = (5, false);
    });
    hold
}

#[test]
fn movement_timers_run_on_past_a_swap_alone() {
    let left = timers(&in_a_leap().app);
    let mut hold = cross(in_a_leap(), By::Swap);
    assert_eq!(timers(&hold.app), left, "the seam's own frame");
    for _ in 0..3 {
        hold.play(1);
    }
    let on = timers(&hold.app);
    let ran = 3.0 * 1000.0 / 60.0;
    assert!((on.0 - (700.0 - ran)).abs() < 0.1, "{on:?}");

    let new = PlayerMovementComponent::from_descriptor(
        &script_ctx(&hold.app).data_registry.borrow().entities[0]
            .movement
            .clone()
            .unwrap(),
    );
    let loaded = cross(in_a_leap(), By::LoadingScreen);
    let loaded = timers(&loaded.app);
    assert_eq!(loaded.0, 0.0);
    assert_eq!(loaded.1, new.air_dashes_remaining);
    assert_eq!(loaded.2, new.air_jumps_remaining);
    assert_eq!((loaded.3, loaded.4), (0.0, 0.0));
}

// Out of the seam's reach the player stands at a start: the dash is still spent, and
// nothing of the place they were in follows.
#[test]
fn a_host_who_takes_a_start_keeps_the_dash_cooldown_alone() {
    let mut app = in_a_leap().app;
    place(&app, local_pawn(&app), OUTSIDE, 0.0, Vec3::ZERO);
    hold_beyond(&mut app, beyond(), &[0]);
    assert!(app.swap_through_seam(DOOR));
    let (cooldown, dashes, jumps, coyote, buffer, ..) = timers(&app);
    assert_eq!((cooldown, dashes, jumps), (700.0, 3, 2));
    assert_eq!((coyote, buffer), (0.0, 0.0));
}

fn immersion(app: &App) -> ImmersionComponent {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let immersion = registry.get_component::<ImmersionComponent>(local_pawn(app));
    *immersion.unwrap()
}

// No splash: the swimmer never stops, and scripts read them as deep on every frame.
#[test]
fn a_swimmer_swims_on_past_a_swap_alone() {
    let swimming = || {
        let hold = in_a_level_of(Some("water"));
        let state = movement(&hold.app).movement_state;
        assert_eq!(state, MovementState::Swim { fluid: 0 });
        hold
    };
    for by in EACH {
        let mut hold = cross_into(swimming(), Some("water"), by);
        let state = movement(&hold.app).movement_state;
        let wet = immersion(&hold.app);
        match by {
            By::Swap => {
                assert_eq!(state, MovementState::Swim { fluid: 0 });
                assert_eq!((wet.immersion, wet.fluid), (1.0, Some(0)));
            }
            By::LoadingScreen => {
                assert_eq!(state, MovementState::Normal);
                assert_eq!(wet.immersion, 0.0);
            }
        }
        hold.play(1);
        let state = movement(&hold.app).movement_state;
        assert_eq!(state, MovementState::Swim { fluid: 0 }, "{by:?}");
    }
    let mut hold = cross_into(swimming(), None, By::Swap);
    assert_eq!(immersion(&hold.app).fluid, None, "of the level entered");
    hold.play(1);
    assert_eq!(movement(&hold.app).movement_state, MovementState::Normal);
}

// ---- A player who is dead or down

#[derive(Debug, Clone, Copy, PartialEq)]
enum Player {
    Alive,
    Dead,
    /// In a life state of the mod's, with health.
    Down,
}

/// A host in the thick of it, as `player`.
fn in_the_thick(player: Player) -> Hold {
    let mut hold = Hold::in_source(ModSet::default(), |app| {
        arm(app);
        swaying(app);
        let ctx = script_ctx(app);
        let mut data = ctx.data_registry.borrow_mut();
        able(&mut data.entities);
        let mut classes = data.entities.clone();
        for class in classes.iter_mut().filter(|it| it.movement.is_some()) {
            let states = ["down", "up"].map(|name| (name.to_string(), LifeStateProfile::default()));
            class.life_states = Some(LifeStatesDescriptor {
                initial: "up".to_string(),
                states: states.into(),
                rejoin: Default::default(),
                npc_states: Default::default(),
                state_ids: Default::default(),
                table_revision: 0,
            });
        }
        data.replace_entity_types(classes);
    });
    let ctx = script_ctx(&hold.app);
    let pawn = local_pawn(&hold.app);
    press(&mut hold, PhysicalInput::Key(KeyCode::KeyD), true);
    for _ in 0..12 {
        hold.play(1);
    }
    {
        let mut registry = ctx.registry.borrow_mut();
        let burn = json!([{ "kind": "status", "name": "burning", "damage": 4, "tickMs": 200,
            "durationMs": 60000 }]);
        registry.set_defense_vocabulary(std::sync::Arc::new(DefenseVocabulary {
            statuses: parse_statuses(Some(&burn), |_| None).unwrap(),
            ..Default::default()
        }));
        let source = registry.intern_status_source("weapon.torch");
        registry.set_status_applications_immediate(true);
        registry.apply_status(pawn, 0, StatusApplier::Source(source), source, None);
        registry.set_status_applications_immediate(false);
    }
    edit_held(&hold.app, 0, |rifle| {
        rifle.magazine = 3;
        rifle.state = WieldableState::Reloading;
        (rifle.state_total_ms, rifle.state_remaining_ms) = (500, 400);
    });
    edit_movement(&hold.app, |it| it.dash_cooldown_ms = 700.0);
    let scripting = &mut hold.app.session.as_mut().unwrap().scripting;
    let red = [0.65, 0.0, 0.0];
    scripting.flash_decay.start([1.0, 0.0, 0.0, 1.0], 15_000.0);
    scripting.vignette_decay.start(red, 0.7, 100.0, 15_000.0);
    scripting.shake_decay.start(12.0, 15_000.0, None);
    match player {
        Player::Alive => {}
        Player::Dead => set_health(&hold.app, 0.0),
        Player::Down => {
            set_health(&hold.app, 40.0);
            let mut registry = ctx.registry.borrow_mut();
            postretro_sim::life_state_commands::set_life_state(
                &ctx,
                &mut registry,
                &[pawn],
                "down",
            );
        }
    }
    hold
}

/// What a player who stands up anew has none of.
#[derive(Debug, PartialEq)]
struct Carried {
    reloads: bool,
    burns: bool,
    dash_spent: bool,
    sways: bool,
    weapon_in_view_moves: bool,
    effects: [bool; 3],
    sees_travel: bool,
}

fn carried(hold: &Hold) -> Carried {
    let app = &hold.app;
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let pawn = local_pawn(app);
    let mut afflicted = registry.statuses().sets().iter();
    let shows = |name: &str| match slot(app, name) {
        Some(SlotValue::Array(channels)) => channels.iter().any(|it| *it != 0.0),
        Some(SlotValue::Number(it)) => it != 0.0,
        _ => false,
    };
    let eye = &app.frame_timing;
    Carried {
        reloads: held(app, 0).state == WieldableState::Reloading,
        burns: afflicted.any(|set| set.entity == pawn && set.instances().count() > 0),
        dash_spent: movement(app).dash_cooldown_ms > 0.0,
        sways: app.view_feel_state.tilt_roll.abs() > 0.05,
        weapon_in_view_moves: app.presentation.weapon_actions.watching().1 > 5.0,
        effects: EFFECTS.map(shows),
        sees_travel: eye.previous_state.position != eye.current_state.position,
    }
}

const ALL: Carried = Carried {
    reloads: true,
    burns: true,
    dash_spent: true,
    sways: true,
    weapon_in_view_moves: true,
    effects: [true; 3],
    sees_travel: true,
};

// They stand up on the other side as at any level change, in the state their class
// starts in, a dead one with full health. The living player shows that each thing would have come.
#[test]
fn a_dead_or_downed_host_stands_up_past_a_swap_with_nothing_of_it() {
    let hold = cross(in_the_thick(Player::Alive), By::Swap);
    assert_eq!(carried(&hold), ALL);

    for player in [Player::Dead, Player::Down] {
        for by in EACH {
            let mut hold = cross(in_the_thick(player), by);
            let log = format!("{player:?} by {by:?}");
            let nothing = Carried {
                reloads: false,
                burns: false,
                dash_spent: false,
                sways: false,
                weapon_in_view_moves: false,
                effects: [false; 3],
                sees_travel: false,
            };
            assert_eq!(carried(&hold), nothing, "{log}");
            let healthy = if player == Player::Dead { 100.0 } else { 40.0 };
            assert_eq!(health(&hold.app), healthy, "{log}");
            let up = script_ctx(&hold.app).data_registry.borrow().entities[0].clone();
            let up = up.life_states.unwrap().initial_state().0;
            assert_eq!(movement(&hold.app).life_state, up, "{log}");
            for _ in 0..5 {
                hold.play(1);
            }
            assert_eq!(health(&hold.app), healthy, "{log}: nothing burns on");
            assert_eq!(movement(&hold.app).life_state, up);
        }
    }
}
