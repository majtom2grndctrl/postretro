// Timed state vocabulary shared by the currently weapon-hosted wieldable machine.
// See: context/lib/entity_model.md §2

use postretro_foundation::{ActivationCursor, ActivationPhase, StrikeChain};
use serde::{Deserialize, Serialize};

/// The live state of the currently equipped wieldable.
///
/// The machine is hosted on [`WeaponComponent`](super::weapon::WeaponComponent) while
/// weapons are the only wieldable kind. Equip states join this enum as new variants
/// when switching owns their behavior.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum WieldableState {
    #[default]
    Idle,
    Charging(ActivationCursor),
    Executing(ActivationCursor),
    Reloading,
    ShellLoading,
    Lowering,
    Raising,
    /// Idle after a strike whose combo a press may still continue. Everything
    /// that leaves this state ends the combo.
    Chained(StrikeChain),
}

impl WieldableState {
    /// The state a tick of execution leaves. `completed`: it ran to its end, so
    /// a strike's chain opens.
    pub fn after_advance(cursor: ActivationCursor, completed: bool) -> Self {
        match cursor.phase {
            ActivationPhase::Charging => Self::Charging(cursor),
            ActivationPhase::Executing | ActivationPhase::Swinging => Self::Executing(cursor),
            ActivationPhase::Terminal => cursor
                .strike
                .filter(|_| completed)
                .and_then(|strike| StrikeChain::after(strike, cursor.token.lane, cursor.mode))
                .map_or(Self::Idle, Self::Chained),
        }
    }

    /// Whether nothing is running, whatever a finished strike left behind.
    pub const fn is_idle(self) -> bool {
        matches!(self, Self::Idle | Self::Chained(_))
    }

    pub const fn activation_cursor(self) -> Option<ActivationCursor> {
        match self {
            Self::Charging(cursor) | Self::Executing(cursor) => Some(cursor),
            _ => None,
        }
    }

    pub const fn allows_fire(self) -> bool {
        match self {
            Self::Idle | Self::Chained(_) => true,
            Self::Charging(_) | Self::Executing(_) => false,
            Self::Reloading => false,
            Self::ShellLoading => false,
            Self::Lowering => false,
            Self::Raising => false,
        }
    }

    pub const fn allows_reload(self) -> bool {
        match self {
            Self::Idle | Self::Chained(_) => true,
            Self::Charging(_) | Self::Executing(_) => false,
            Self::Reloading => false,
            Self::ShellLoading => false,
            Self::Lowering => false,
            Self::Raising => false,
        }
    }

    pub const fn is_reload_activity(self) -> bool {
        match self {
            Self::Idle | Self::Chained(_) => false,
            Self::Charging(_) | Self::Executing(_) => false,
            Self::Reloading => true,
            Self::ShellLoading => true,
            Self::Lowering => false,
            Self::Raising => false,
        }
    }

    pub const fn is_timed_state(self) -> bool {
        match self {
            Self::Idle | Self::Chained(_) => false,
            Self::Charging(_) | Self::Executing(_) => false,
            Self::Reloading => true,
            Self::ShellLoading => true,
            Self::Lowering => true,
            Self::Raising => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_predicates_define_each_shipped_legality_row() {
        assert_eq!(
            (
                WieldableState::Idle.allows_fire(),
                WieldableState::Idle.allows_reload(),
                WieldableState::Idle.is_reload_activity(),
                WieldableState::Idle.is_timed_state(),
            ),
            (true, true, false, false)
        );
        assert_eq!(
            (
                WieldableState::Reloading.allows_fire(),
                WieldableState::Reloading.allows_reload(),
                WieldableState::Reloading.is_reload_activity(),
                WieldableState::Reloading.is_timed_state(),
            ),
            (false, false, true, true)
        );
        assert_eq!(
            (
                WieldableState::ShellLoading.allows_fire(),
                WieldableState::ShellLoading.allows_reload(),
                WieldableState::ShellLoading.is_reload_activity(),
                WieldableState::ShellLoading.is_timed_state(),
            ),
            (false, false, true, true)
        );
        for state in [WieldableState::Lowering, WieldableState::Raising] {
            assert_eq!(
                (
                    state.allows_fire(),
                    state.allows_reload(),
                    state.is_reload_activity(),
                    state.is_timed_state()
                ),
                (false, false, false, true)
            );
        }
    }
}
