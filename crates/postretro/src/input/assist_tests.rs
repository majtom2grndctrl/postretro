// The `assist` command: relevance, its engine default on Use's inputs, how a
// teammate in reach decides a shared key, the rebuild rule, and the level reaching `SimCommand`.
// See: context/lib/input.md §2 (Relevance, Activators, Shared keys)

use gilrs::Button as GilrsButton;
use winit::keyboard::KeyCode;

use super::binding_table::{
    AuthorBinding, AuthorLayer, BindingOrigin, EffectiveTable, PlayerLayer,
};
use super::commands::Command;
use super::device_family::DeviceFamily;
use super::glyphs::{GlyphView, resolve_glyph};
use super::input_names::{DeviceClass, input_label};
use super::relevance::{Relevance, RelevanceFacts};
use super::snapshot::ActionSnapshot;
use super::types::{
    Activator, ActivatorKind, ButtonState, DEFAULT_ACTIVATOR_THRESHOLD, PhysicalInput,
};
use super::{Action, InputSystem};

const KBM: DeviceClass = DeviceClass::KeyboardMouse;
const PAD: DeviceClass = DeviceClass::Gamepad;
const KEY_E: PhysicalInput = PhysicalInput::Key(KeyCode::KeyE);
const WEST: PhysicalInput = PhysicalInput::GamepadButton(GilrsButton::West);
/// Past the default hold threshold.
const PAST_HOLD: f64 = DEFAULT_ACTIVATOR_THRESHOLD as f64 + 0.1;

fn facts(assistable: bool) -> RelevanceFacts {
    RelevanceFacts {
        assistable,
        ..RelevanceFacts::default()
    }
}

fn table_with(author: &AuthorLayer, player: &PlayerLayer, assistable: bool) -> EffectiveTable {
    EffectiveTable::build(author, player, facts(assistable), false)
}

fn engine_table(assistable: bool) -> EffectiveTable {
    table_with(&AuthorLayer::default(), &PlayerLayer::default(), assistable)
}

fn on_input(table: &EffectiveTable, input: PhysicalInput) -> Vec<(Command, ActivatorKind)> {
    table
        .entries()
        .iter()
        .filter(|entry| {
            entry.input == input && entry.command.context() == super::CommandContext::Gameplay
        })
        .map(|entry| (entry.command, entry.activator.kind))
        .collect()
}

/// The command the frame loop builds from a snapshot: `Action::Assist`'s level
/// read as `frame_loop` reads it, passed through `build_sim_command`.
fn sim_command(snapshot: &ActionSnapshot) -> postretro_sim::sim::SimCommand {
    let camera = crate::camera::Camera::new(glam::Vec3::ZERO, 0.0, 0.0);
    crate::build_sim_command(
        snapshot,
        &camera,
        crate::sim_intents::SimIntents {
            use_: matches!(snapshot.button(Action::Use), ButtonState::Pressed),
            assist: snapshot.button(Action::Assist).is_active(),
            ..Default::default()
        },
    )
}

/// Snapshot `sys` at each time and collect `action`'s states.
fn states(sys: &mut InputSystem, action: Action, times: &[f64]) -> Vec<ButtonState> {
    times
        .iter()
        .map(|t| sys.snapshot_at(*t).button(action))
        .collect()
}

fn pressed_count(states: &[ButtonState]) -> usize {
    states
        .iter()
        .filter(|state| **state == ButtonState::Pressed)
        .count()
}

// --- Relevance, listing, glyphs ---

#[test]
fn irrelevant_assist_is_unbound_unlisted_and_draws_no_glyph() {
    let table = engine_table(false);
    assert_eq!(table.relevance(Command::Assist), Relevance::Irrelevant);
    assert!(
        table
            .entries()
            .iter()
            .all(|entry| entry.command != Command::Assist)
    );
    assert!(
        table
            .conflicting_pairs()
            .iter()
            .all(|(a, b)| a.command != Command::Assist && b.command != Command::Assist)
    );
    assert_eq!(
        on_input(&table, KEY_E),
        [(Command::Use, ActivatorKind::Press)]
    );
    assert_eq!(
        on_input(&table, WEST),
        [(Command::Use, ActivatorKind::Press)]
    );
    let glyph = resolve_glyph(
        &table,
        &Default::default(),
        DeviceFamily::KeyboardMouse,
        Command::Assist,
        |_| false,
    );
    assert_eq!(glyph, None);
}

#[test]
fn relevant_assist_presses_on_key_e_and_west_beside_use_with_no_conflict() {
    let table = engine_table(true);
    assert_eq!(table.relevance(Command::Assist), Relevance::Relevant);
    for input in [KEY_E, WEST] {
        assert_eq!(
            on_input(&table, input),
            [
                (Command::Use, ActivatorKind::Press),
                (Command::Assist, ActivatorKind::Press),
            ],
            "{input:?}"
        );
    }
    assert_eq!(table.conflicting_pairs(), []);
    assert!(table.suppressed().is_empty());

    for entry in table.entries() {
        assert_eq!(entry.origin, BindingOrigin::Engine);
        assert_eq!(entry.activator, Activator::PRESS, "{}", entry.command.id());
    }

    // Both glyphs draw the shared input.
    for (family, input) in [
        (DeviceFamily::KeyboardMouse, KEY_E),
        (DeviceFamily::Xbox, WEST),
    ] {
        assert_eq!(
            resolve_glyph(&table, &Default::default(), family, Command::Assist, |_| {
                false
            }),
            Some(GlyphView::Label(input_label(input))),
        );
    }
}

#[test]
fn a_player_row_binding_use_on_key_e_keeps_the_engine_assist_there() {
    let player = PlayerLayer {
        rows: [((Command::Use, KBM), vec![Some(KEY_E)])]
            .into_iter()
            .collect(),
    };
    let table = table_with(&AuthorLayer::default(), &player, true);
    assert_eq!(table.inputs(Command::Assist, KBM), [KEY_E]);
    assert_eq!(table.inputs(Command::Assist, PAD), [WEST]);
    assert!(table.displaced().is_empty());
}

fn author(rows: &[(Command, PhysicalInput, ActivatorKind)]) -> AuthorLayer {
    let mut author = AuthorLayer::default();
    for &(command, input, kind) in rows {
        author.manifest_order.push(command);
        let binding = AuthorBinding {
            input,
            activator: Activator::new(kind),
        };
        author
            .defaults
            .insert((command, DeviceClass::of(input)), vec![binding]);
    }
    author
}

#[test]
fn a_press_of_assist_shares_a_key_only_with_commands_that_can_share_one() {
    const KEY_V: PhysicalInput = PhysicalInput::Key(KeyCode::KeyV);
    for (other, kind, shares) in [
        (Command::Use, ActivatorKind::Press, true),
        (Command::Jump, ActivatorKind::Press, true),
        (Command::Crouch, ActivatorKind::Hold, true),
        (Command::Drop, ActivatorKind::Tap, true),
        (Command::Shoot, ActivatorKind::Press, false),
    ] {
        let author = author(&[
            (Command::Assist, KEY_V, ActivatorKind::Press),
            (other, KEY_V, kind),
        ]);
        let facts = RelevanceFacts {
            crouch: true,
            ..facts(true)
        };
        let table = EffectiveTable::build(&author, &PlayerLayer::default(), facts, false);
        let both = on_input(&table, KEY_V).len() == 2;
        assert_eq!(both, shares, "{} {kind:?}", other.id());
    }

    // As a hold it follows the rule of every hold: one short command beside it.
    let holds = [
        (Command::Assist, KEY_V, ActivatorKind::Hold),
        (Command::Drop, KEY_V, ActivatorKind::Hold),
    ];
    let table = table_with(&author(&holds), &PlayerLayer::default(), true);
    assert_eq!(on_input(&table, KEY_V).len(), 1);

    // A wheel notch has no moment at which to choose.
    let wheel = PhysicalInput::MouseWheelUp;
    let notches = [
        (Command::Assist, wheel, ActivatorKind::Press),
        (Command::Jump, wheel, ActivatorKind::Press),
    ];
    let table = table_with(&author(&notches), &PlayerLayer::default(), true);
    assert_eq!(on_input(&table, wheel).len(), 1);
}

// Regression: a hold the author put on a key left when the player moved revive
// there, as if revive had to wait for it.
#[test]
fn a_player_may_put_revive_on_a_key_where_the_author_holds_something() {
    const KEY_V: PhysicalInput = PhysicalInput::Key(KeyCode::KeyV);
    let author = author(&[(Command::Drop, KEY_V, ActivatorKind::Hold)]);
    let player = PlayerLayer {
        rows: [((Command::Assist, KBM), vec![Some(KEY_V)])]
            .into_iter()
            .collect(),
    };
    let table = table_with(&author, &player, true);
    assert_eq!(table.inputs(Command::Assist, KBM), [KEY_V]);
    assert_eq!(table.inputs(Command::Drop, KBM), [KEY_V]);
}

// --- Shared-key resolution ---

#[test]
fn a_teammate_in_reach_gives_the_key_to_assist_and_none_gives_it_to_use() {
    for reviving in [true, false] {
        for pad in [false, true] {
            let mut sys = InputSystem::new(engine_table(true).gameplay_bindings());
            let edge = |sys: &mut InputSystem, down: bool, t: f64| {
                if pad {
                    sys.handle_gamepad_button_event_at(GilrsButton::West, down, t);
                } else {
                    sys.handle_keyboard_event_at(KeyCode::KeyE, down, t);
                }
            };
            sys.set_teammate_in_reach(reviving);
            edge(&mut sys, true, 0.0);
            let mut use_states = Vec::new();
            for t in [0.01, PAST_HOLD, PAST_HOLD + 0.1] {
                let snap = sys.snapshot_at(t);
                use_states.push(snap.button(Action::Use));
                assert_eq!(sim_command(&snap).assist_held, reviving, "pad: {pad}");
                // What changes while the key is down changes nothing here.
                sys.set_teammate_in_reach(!reviving);
            }
            edge(&mut sys, false, PAST_HOLD + 0.2);
            for t in [PAST_HOLD + 0.25, PAST_HOLD + 0.3] {
                let snap = sys.snapshot_at(t);
                use_states.push(snap.button(Action::Use));
                assert!(!sim_command(&snap).assist_held, "release clears the level");
            }
            let pressed = usize::from(!reviving);
            assert_eq!(pressed_count(&use_states), pressed, "{use_states:?}");
            assert_eq!(use_states[0] == ButtonState::Pressed, !reviving);
        }
    }
}

#[test]
fn irrelevant_assist_leaves_use_firing_on_press() {
    let table = engine_table(false);
    let mut sys = InputSystem::new(table.gameplay_bindings());
    sys.handle_keyboard_event_at(KeyCode::KeyE, true, 0.0);
    let snap = sys.snapshot_at(0.01);
    assert_eq!(snap.button(Action::Use), ButtonState::Pressed);
    let snap = sys.snapshot_at(PAST_HOLD);
    assert!(!sim_command(&snap).assist_held);
}

// --- Any binding sets the level ---

#[test]
fn an_author_press_or_hold_row_sets_assist_held_while_down_and_clears_on_release() {
    for (kind, fires_at) in [
        (ActivatorKind::Press, 0.01),
        (ActivatorKind::Hold, PAST_HOLD),
    ] {
        let author = AuthorLayer {
            defaults: [(
                (Command::Assist, KBM),
                vec![AuthorBinding {
                    input: PhysicalInput::Key(KeyCode::KeyV),
                    activator: Activator::new(kind),
                }],
            )]
            .into_iter()
            .collect(),
            manifest_order: vec![Command::Assist],
            ..AuthorLayer::default()
        };
        let table = table_with(&author, &PlayerLayer::default(), true);
        let mut sys = InputSystem::new(table.gameplay_bindings());
        sys.handle_keyboard_event_at(KeyCode::KeyV, true, 0.0);
        let held: Vec<bool> = [fires_at, fires_at + 0.05, fires_at + 0.1]
            .iter()
            .map(|t| sim_command(&sys.snapshot_at(*t)).assist_held)
            .collect();
        assert_eq!(held, [true, true, true], "{kind:?}");
        sys.handle_keyboard_event_at(KeyCode::KeyV, false, fires_at + 0.2);
        assert!(!sim_command(&sys.snapshot_at(fires_at + 0.25)).assist_held);
    }
}

// --- Orderings ---

/// Relevance gained while `KeyE` is held. Use fired on the press; the rebuild
/// that adds `assist` waits for a fresh press, so the held key never sets
/// `assist_held` and its release fires nothing.
#[test]
fn relevance_gained_mid_press_waits_for_a_fresh_press() {
    let mut sys = InputSystem::new(engine_table(false).gameplay_bindings());
    sys.set_teammate_in_reach(true);
    sys.handle_keyboard_event_at(KeyCode::KeyE, true, 0.0);
    let mut use_states = states(&mut sys, Action::Use, &[0.01]);
    assert_eq!(use_states, [ButtonState::Pressed]);

    sys.set_bindings_at(engine_table(true).gameplay_bindings(), 0.05);
    for t in [0.1, PAST_HOLD, PAST_HOLD + 0.5] {
        let snap = sys.snapshot_at(t);
        use_states.push(snap.button(Action::Use));
        assert!(!sim_command(&snap).assist_held, "t = {t}");
    }
    sys.handle_keyboard_event_at(KeyCode::KeyE, false, 1.0);
    for t in [1.01, 1.1] {
        let snap = sys.snapshot_at(t);
        use_states.push(snap.button(Action::Use));
        assert!(!snap.button(Action::Assist).is_active());
    }
    assert_eq!(pressed_count(&use_states), 1, "{use_states:?}");

    // A fresh press resolves against the new table.
    sys.handle_keyboard_event_at(KeyCode::KeyE, true, 2.0);
    assert!(sim_command(&sys.snapshot_at(2.01)).assist_held);
}

/// Relevance lost while `assist` is down. The rebuild lifts it at once, the
/// next command carries `assist_held` false as a release does, and Use does
/// not fire on the release.
#[test]
fn relevance_lost_mid_revive_lifts_assist_at_once() {
    let mut sys = InputSystem::new(engine_table(true).gameplay_bindings());
    sys.set_teammate_in_reach(true);
    sys.handle_keyboard_event_at(KeyCode::KeyE, true, 0.0);
    assert!(sim_command(&sys.snapshot_at(0.01)).assist_held);

    sys.set_bindings_at(engine_table(false).gameplay_bindings(), 0.05);
    let mut use_states = Vec::new();
    for t in [0.06, 0.2] {
        let snap = sys.snapshot_at(t);
        use_states.push(snap.button(Action::Use));
        assert!(!sim_command(&snap).assist_held, "t = {t}");
    }
    sys.handle_keyboard_event_at(KeyCode::KeyE, false, 1.0);
    use_states.extend(states(&mut sys, Action::Use, &[1.01, 1.1]));
    assert_eq!(pressed_count(&use_states), 0, "{use_states:?}");
}

/// A rebuild that leaves the key's bindings as they were leaves its choice.
#[test]
fn a_rebuild_that_changes_nothing_on_the_key_keeps_it_reviving() {
    let mut sys = InputSystem::new(engine_table(true).gameplay_bindings());
    sys.set_teammate_in_reach(true);
    sys.handle_keyboard_event_at(KeyCode::KeyE, true, 0.0);
    sys.snapshot_at(0.01);
    sys.set_bindings_at(engine_table(true).gameplay_bindings(), 0.05);
    let snap = sys.snapshot_at(0.1);
    assert!(sim_command(&snap).assist_held && !snap.button(Action::Use).is_active());
    sys.handle_keyboard_event_at(KeyCode::KeyE, false, 0.2);
    let snap = sys.snapshot_at(0.25);
    assert!(!sim_command(&snap).assist_held);
    assert_eq!(snap.button(Action::Use), ButtonState::Inactive);
}

/// Focus lost mid-revive. `clear_all` lifts `assist` without a pulse, the next
/// command carries `assist_held` false, and Use does not fire.
#[test]
fn focus_loss_mid_revive_lifts_assist_without_a_pulse_and_fires_no_use() {
    let mut sys = InputSystem::new(engine_table(true).gameplay_bindings());
    sys.set_teammate_in_reach(true);
    sys.handle_keyboard_event_at(KeyCode::KeyE, true, 0.0);
    assert!(sim_command(&sys.snapshot_at(0.1)).assist_held);
    sys.clear_all_at(0.11);
    let snap = sys.snapshot_at(0.12);
    assert_eq!(snap.button(Action::Assist), ButtonState::Inactive);
    assert!(!sim_command(&snap).assist_held);
    let mut use_states = vec![snap.button(Action::Use)];
    sys.handle_keyboard_event_at(KeyCode::KeyE, false, 1.0);
    use_states.extend(states(&mut sys, Action::Use, &[1.01, 1.1]));
    assert_eq!(pressed_count(&use_states), 0);
}
