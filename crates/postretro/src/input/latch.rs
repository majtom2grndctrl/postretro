// Render-rate to fixed-tick carry of gameplay press edges.
// See: context/lib/input.md §2 (Weapon edges)

use std::collections::HashSet;

use super::activation::ActivationInputCapture;
use super::attack_mode_selection::AttackModeSelection;
use super::snapshot::ActionSnapshot;
use super::types::{Action, ButtonState};
use super::wieldable_selection::WieldableSelection;

/// Carries button press edges across render frames until fixed game logic runs.
///
/// `InputSystem::snapshot()` still advances at render rate so per-frame
/// consumers see fresh state, but fixed-tick gameplay must not miss a one-frame
/// `Pressed` edge on frames where the accumulator produces zero ticks.
#[derive(Debug, Default)]
pub struct GameplayInputLatch {
    pub activation: ActivationInputCapture,
    pressed_buttons: HashSet<Action>,
    wieldable_selection: WieldableSelection,
    attack_mode_selection: AttackModeSelection,
}

/// The buttons and axes one frame's fixed ticks run on. The first tick takes every
/// press edge latched since the last one; the rest read the buttons as they are now,
/// for a tap may be over by then.
#[derive(Debug, Clone)]
pub struct TickSnapshots {
    first: ActionSnapshot,
    /// `None` when they read as the first does.
    later: Option<ActionSnapshot>,
}

impl TickSnapshots {
    /// Every tick on neutral input.
    pub fn neutral() -> Self {
        Self {
            first: ActionSnapshot::neutral(),
            later: None,
        }
    }

    pub fn for_tick(&self, tick_index: u32) -> &ActionSnapshot {
        self.later
            .as_ref()
            .filter(|_| tick_index > 0)
            .unwrap_or(&self.first)
    }
}

impl GameplayInputLatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.activation.suspend();
        self.pressed_buttons.clear();
        self.wieldable_selection.clear();
        self.attack_mode_selection.clear();
    }

    /// Selector presses gathered since the last real fixed tick took them.
    pub fn take_attack_mode_selection(
        &mut self,
    ) -> postretro_sim::weapon::mode_selection::AttackModeSelectorInput {
        self.attack_mode_selection.take()
    }

    pub fn wieldable_selection_mut(&mut self) -> &mut WieldableSelection {
        &mut self.wieldable_selection
    }

    pub fn wieldable_selection(&self) -> &WieldableSelection {
        &self.wieldable_selection
    }

    pub fn snapshot_for_ticks(
        &mut self,
        frame_snapshot: &ActionSnapshot,
        ticks: u32,
    ) -> Option<TickSnapshots> {
        self.activation.observe(frame_snapshot);
        self.attack_mode_selection.observe(frame_snapshot);
        for (&action, &state) in &frame_snapshot.button_states {
            if state == ButtonState::Pressed {
                self.pressed_buttons.insert(action);
            }
        }

        if ticks == 0 {
            return None;
        }

        let mut first = frame_snapshot.clone();
        let later = (ticks > 1 && !self.pressed_buttons.is_empty()).then(|| {
            let mut later = frame_snapshot.clone();
            for state in later.button_states.values_mut() {
                if *state == ButtonState::Pressed {
                    *state = ButtonState::Held;
                }
            }
            later
        });
        for action in self.pressed_buttons.drain() {
            first.button_states.insert(action, ButtonState::Pressed);
        }
        Some(TickSnapshots { first, later })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Regression: every tick of a frame read a latched press, so one whose button was
    // already up read as held to the frame's end.
    #[test]
    fn gameplay_input_latch_later_ticks_read_the_buttons_as_they_are() {
        let press = |state| ActionSnapshot::with_button_state(Action::Shoot, state);
        for (now, later) in [
            (ButtonState::Released, ButtonState::Released),
            (ButtonState::Inactive, ButtonState::Inactive),
            (ButtonState::Held, ButtonState::Held),
            (ButtonState::Pressed, ButtonState::Held),
        ] {
            let mut latch = GameplayInputLatch::new();
            assert!(
                latch
                    .snapshot_for_ticks(&press(ButtonState::Pressed), 0)
                    .is_none()
            );
            let ticks = latch.snapshot_for_ticks(&press(now), 3).unwrap();
            let read = [0, 1, 2].map(|tick| ticks.for_tick(tick).button(Action::Shoot));
            assert_eq!(read, [ButtonState::Pressed, later, later], "{now:?}");
        }
    }
}
