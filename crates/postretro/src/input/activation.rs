//! Render-rate weapon edges, consumed by real fixed-tick input commands.
use super::{Action, ActionSnapshot, ButtonState};
use postretro_foundation::{ActivationInput, ActivationLane, ActivationRelease, ActivationToken};

#[derive(Debug, Default)]
pub struct ActivationInputCapture {
    pressed: [bool; ActivationLane::COUNT],
    released: [bool; ActivationLane::COUNT],
    active: Option<ActivationToken>,
    /// The starts whose trigger was up again before their own tick, and whose release
    /// that tick's command did not carry. Whichever of them runs, its release goes
    /// next.
    let_go: [Option<ActivationToken>; ActivationLane::COUNT],
    pending_cancel: Option<ActivationToken>,
    local_tick: u32,
}
impl ActivationInputCapture {
    pub fn observe(&mut self, snapshot: &ActionSnapshot) {
        for lane in ActivationLane::ALL {
            let button = snapshot.button(match lane {
                ActivationLane::Primary => Action::Shoot,
                ActivationLane::Secondary => Action::AltFire,
                ActivationLane::Quick => Action::QuickMelee,
            });
            self.observe_lane(lane, button);
        }
    }
    pub fn observe_lane(&mut self, lane: ActivationLane, button: ButtonState) {
        self.pressed[lane.index()] |= button == ButtonState::Pressed;
        self.released[lane.index()] |= button == ButtonState::Released;
    }
    pub fn suspend(&mut self) {
        if let Some(token) = self.active.take()
            && self.pending_cancel != Some(token)
        {
            self.pending_cancel = Some(token);
        }
        self.let_go = [None; ActivationLane::COUNT];
        self.pressed = [false; ActivationLane::COUNT];
        self.released = [false; ActivationLane::COUNT];
    }
    /// Predicted idle/recovery logic calls this for a held restart; no host path
    /// invents a restart from a synthetic held command.
    #[cfg(test)]
    pub fn request_restart(&mut self, lane: ActivationLane) {
        self.pressed[lane.index()] = true;
    }
    pub fn set_active(&mut self, token: Option<ActivationToken>) {
        self.active = token.filter(|token| self.pending_cancel != Some(*token));
    }
    pub fn terminal(&mut self, token: ActivationToken) {
        if self.active == Some(token) {
            self.active = None;
        }
    }
    pub fn next_local_tick(&mut self) -> u32 {
        let tick = self.local_tick;
        self.local_tick = tick.wrapping_add(1);
        tick
    }
    pub fn command(&mut self, tick: u32) -> ActivationInput {
        let mut input = ActivationInput {
            cancel: self.pending_cancel.take(),
            ..ActivationInput::default()
        };
        let let_go = std::mem::take(&mut self.let_go);
        let lane = postretro_sim::weapon::PRESS_ORDER
            .into_iter()
            .find(|lane| self.pressed[lane.index()]);
        if let Some(lane) = lane {
            let token = ActivationToken {
                start_tick: tick,
                lane,
            };
            input.initiation = Some(token);
            // A blocked press is consumed by the executor, never held in this latch.
            if self.active.is_none() {
                self.active = Some(token);
            }
        }
        if let Some(token) = self
            .active
            .filter(|token| self.released[token.lane.index()] || let_go.contains(&Some(*token)))
        {
            input.release = Some(ActivationRelease {
                token,
                release_tick: tick,
            });
        }
        // A command has one release, and names one start. Which of the triggers tapped
        // for it starts anything is not known yet: a refused start leaves the tick to
        // the pawn's other weapon.
        for lane in ActivationLane::ALL {
            let token = ActivationToken {
                start_tick: tick,
                lane,
            };
            let tapped = self.pressed[lane.index()] && self.released[lane.index()];
            let told = input.release.is_some_and(|release| release.token == token);
            self.let_go[lane.index()] = (tapped && !told).then_some(token);
        }
        self.pressed = [false; ActivationLane::COUNT];
        self.released = [false; ActivationLane::COUNT];
        input
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn activation_capture_preserves_press_release_before_fixed_tick() {
        let mut capture = ActivationInputCapture::default();
        let mut snapshot = ActionSnapshot::neutral();
        snapshot
            .button_states
            .insert(Action::AltFire, ButtonState::Pressed);
        capture.observe(&snapshot);
        snapshot
            .button_states
            .insert(Action::AltFire, ButtonState::Released);
        capture.observe(&snapshot);
        let input = capture.command(44);
        assert_eq!(input.initiation.unwrap().lane, ActivationLane::Secondary);
        assert_eq!(input.release.unwrap().token, input.initiation.unwrap());
        assert!(capture.command(45).initiation.is_none());
    }
    #[test]
    fn activation_capture_rejected_old_token_does_not_capture_new_quick_release() {
        let mut capture = ActivationInputCapture::default();
        capture.request_restart(ActivationLane::Primary);
        let old = capture.command(8).initiation.unwrap();
        capture.terminal(old);
        let mut edge = ActionSnapshot::neutral();
        edge.button_states
            .insert(Action::AltFire, ButtonState::Pressed);
        capture.observe(&edge);
        edge.button_states
            .insert(Action::AltFire, ButtonState::Released);
        capture.observe(&edge);
        let new = capture.command(9);
        assert_eq!(new.release.unwrap().token, new.initiation.unwrap());
        capture.terminal(old);
        assert_eq!(
            capture.active, new.initiation,
            "stale terminal cannot clear newer token"
        );
    }
    fn tapped(action: Action) -> [ActionSnapshot; 2] {
        [ButtonState::Pressed, ButtonState::Released]
            .map(|state| ActionSnapshot::with_button_state(action, state))
    }

    // Regression: the release went nowhere, and the start charged on for good.
    #[test]
    fn activation_capture_a_tap_that_takes_over_is_let_go_of_on_the_next_tick() {
        let hand = ActivationToken {
            start_tick: 3,
            lane: ActivationLane::Primary,
        };
        let releases = |capture: &mut ActivationInputCapture, tick, live| {
            capture.set_active(live);
            let release = capture.command(tick).release;
            release.map(|release| (release.token, release.release_tick))
        };
        for taken_over in [true, false] {
            let mut capture = ActivationInputCapture::default();
            capture.set_active(Some(hand));
            for edge in tapped(Action::QuickMelee) {
                capture.observe(&edge);
            }
            let input = capture.command(9);
            let tap = input.initiation.unwrap();
            assert_eq!(tap.lane, ActivationLane::Quick);
            assert_eq!(input.release, None, "the hand's trigger is still down");
            let live = if taken_over { tap } else { hand };
            let expected = taken_over.then_some((tap, 10));
            assert_eq!(releases(&mut capture, 10, Some(live)), expected);
            assert_eq!(releases(&mut capture, 11, Some(live)), None, "once");
        }
        // Both triggers come up together: the hand's own release goes first.
        let mut capture = ActivationInputCapture::default();
        capture.set_active(Some(hand));
        for edge in tapped(Action::QuickMelee) {
            capture.observe(&edge);
        }
        let [_, let_go] = tapped(Action::Shoot);
        capture.observe(&let_go);
        assert_eq!(releases(&mut capture, 9, Some(hand)), Some((hand, 9)));
    }

    /// A suspension on a frame with no fixed tick latches its cancel for the
    /// next ticked command, once, however often UI capture repeats before it.
    #[test]
    fn activation_capture_zero_tick_cancel_rides_the_next_fixed_tick_once() {
        let mut capture = ActivationInputCapture::default();
        capture.request_restart(ActivationLane::Primary);
        let token = capture.command(8).initiation.unwrap();
        capture.suspend();
        // A UI capture/refocus can repeat without any real command.
        capture.set_active(Some(token));
        capture.suspend();
        assert_eq!(capture.command(9).cancel, Some(token));
        assert_eq!(capture.command(10).cancel, None);
    }
}
