// What a strike leaves on its weapon once it is over, and what ends that early.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_foundation::ActivationToken;

use super::WeaponComponent;
use crate::components::wieldable_state::WieldableState;

impl WeaponComponent {
    /// Whether the strike `token` started is live, ran to its end or was cancelled
    /// by its owner. `false`: something else cut it.
    pub fn strike_stands(&self, token: ActivationToken) -> bool {
        self.finished_strike == Some(token)
            || self
                .state
                .activation_cursor()
                .is_some_and(|cursor| cursor.token == token)
    }

    /// Forget what a cut takes from a strike, finished or not, besides the state
    /// it runs in: a press kept to start next, the swing shown and its end.
    pub fn drop_strike_leftovers(&mut self) {
        self.kept_press = None;
        self.swing = None;
        self.finished_strike = None;
    }

    /// The client cut its work under a strike this weapon has finished. Its chain
    /// takes no start from the cut's tick on, and the swing it shows ends there.
    /// `cut_after(tick)`: the client tick of the first cut after `tick`.
    ///
    /// Both count from the strike's own client tick, which the host may run late:
    /// a start made before the cut still continues the chain. Call before each
    /// tick's advance.
    pub fn end_at_client_cut(&mut self, cut_after: impl Fn(u32) -> Option<u32>) {
        if let WieldableState::Chained(chain) = &mut self.state
            && let Some(cut) = cut_after(chain.base_tick)
        {
            // At least 1: the cut came after the strike began.
            let last = cut.wrapping_sub(chain.base_tick) - 1;
            chain.ticks.last = chain.ticks.last.min(last);
            if chain.ticks.last < chain.ticks.opens {
                self.state = WieldableState::Idle;
            }
        }
        if let Some((swing, age)) = self.swing_begun()
            && let Some(cut) = cut_after(swing.base_tick)
            // The coming tick is the swing's `age + 1`th.
            && age + 1 >= cut.wrapping_sub(swing.base_tick)
        {
            self.swing = None;
        }
    }
}
