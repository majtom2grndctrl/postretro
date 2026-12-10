// Render-rate to fixed-tick carry of attack-mode selector presses.
// See: context/lib/input.md §2 (Weapon edges)

use postretro_sim::weapon::mode_selection::AttackModeSelectorInput;

use super::snapshot::ActionSnapshot;
use super::types::{Action, ButtonState};

/// The index commands in list order: `select_attack_mode_1` applies index 0.
const INDEX_ACTIONS: [Action; 10] = [
    Action::SelectAttackMode1,
    Action::SelectAttackMode2,
    Action::SelectAttackMode3,
    Action::SelectAttackMode4,
    Action::SelectAttackMode5,
    Action::SelectAttackMode6,
    Action::SelectAttackMode7,
    Action::SelectAttackMode8,
    Action::SelectAttackMode9,
    Action::SelectAttackMode10,
];

/// Selector presses gathered across render frames until the next fixed tick
/// takes them. Only press edges count: holding a selector never repeats.
#[derive(Debug, Default)]
pub struct AttackModeSelection {
    pending: AttackModeSelectorInput,
}

impl AttackModeSelection {
    pub fn observe(&mut self, snapshot: &ActionSnapshot) {
        let pressed = |action| snapshot.button(action) == ButtonState::Pressed;
        if pressed(Action::CycleAttackModeNext) {
            self.pending.next = self.pending.next.saturating_add(1);
        }
        if pressed(Action::CycleAttackModePrevious) {
            self.pending.previous = self.pending.previous.saturating_add(1);
        }
        if let Some(index) = INDEX_ACTIONS.iter().rposition(|action| pressed(*action)) {
            self.pending.index = Some(index as u8);
        }
    }

    /// The presses for one real fixed tick; empty when none arrived.
    pub fn take(&mut self) -> AttackModeSelectorInput {
        std::mem::take(&mut self.pending)
    }

    pub fn clear(&mut self) {
        self.pending = AttackModeSelectorInput::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(actions: &[Action]) -> ActionSnapshot {
        let mut snapshot = ActionSnapshot::neutral();
        for action in actions {
            snapshot.button_states.insert(*action, ButtonState::Pressed);
        }
        snapshot
    }

    // O15: several selector presses reach one tick as one input set, which the
    // weapon resolves to one mode; a tick with none carries none.
    #[test]
    fn one_tick_selector_inputs_resolve_to_one_mode() {
        let mut selection = AttackModeSelection::default();
        // Render-only frames between two ticks gather every press.
        selection.observe(&frame(&[Action::CycleAttackModeNext]));
        selection.observe(&frame(&[Action::CycleAttackModePrevious]));
        selection.observe(&frame(&[
            Action::CycleAttackModeNext,
            Action::SelectAttackMode3,
        ]));
        assert_eq!(
            selection.take(),
            AttackModeSelectorInput {
                index: Some(2),
                next: 2,
                previous: 1,
            }
        );
        assert!(
            selection.take().is_empty(),
            "a tick with no press sends none"
        );
        // A held selector is one press.
        let mut held = ActionSnapshot::neutral();
        held.button_states
            .insert(Action::CycleAttackModeNext, ButtonState::Held);
        selection.observe(&held);
        assert!(selection.take().is_empty());
    }
}
