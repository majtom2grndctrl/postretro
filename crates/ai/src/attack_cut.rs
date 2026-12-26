// What ends an enemy's attack in progress before the attack itself does.
// Compute reads it from the brain; arbitration and apply carry it out.
// See: context/lib/entity_model.md §7c

use postretro_entities::components::brain::BrainComponent;

/// Why this tick cuts the enemy's attack in progress, if it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AttackCut {
    None,
    /// A flinch, or a brain stopped and brought back since its last run: the
    /// burst in flight cancels unspent, and a turn the enemy holds stays under
    /// the ordinary rules.
    Flinch,
    /// The active path is staggered: the burst cancels unspent, every turn the
    /// enemy holds ends before this tick's grants, and it gives up its place
    /// in line.
    Stagger,
}

impl AttackCut {
    /// Read once transitions have settled the path. `interrupted` is a flinch
    /// or a recovery as the tick began, which a transition may since have
    /// cleared. A stagger is read from the path on every tick, not on the entry
    /// alone, so no way into the activity can miss it.
    pub(crate) fn read(brain: &BrainComponent, interrupted: bool) -> Self {
        if brain.is_staggered() {
            Self::Stagger
        } else if interrupted {
            Self::Flinch
        } else {
            Self::None
        }
    }

    /// Whether the burst in flight cancels.
    pub(crate) fn cancels_burst(self) -> bool {
        self != Self::None
    }

    /// Whether every held turn ends, and the place in line with it.
    pub(crate) fn ends_turns(self) -> bool {
        self == Self::Stagger
    }
}
