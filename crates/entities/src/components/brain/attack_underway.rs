// The attack one brain is in and the target it began on. Storage only:
// `postretro-ai`'s `kept_target` owns every rule that writes it.
// See: context/lib/entity_model.md §7c

use postretro_foundation::MAX_BEHAVIOR_NESTING_DEPTH;

use super::BrainComponent;
use crate::registry::EntityId;

/// An attack in progress. Transient like the turns it sits beside: a restored
/// brain is in none until its next run finds one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AttackUnderway {
    /// Whom it began on. The enemy takes no other target until it ends, not
    /// even once this one is gone.
    pub target: EntityId,
    /// `target`'s life counter then: its respawn is another target.
    pub target_life: u32,
    /// The marked attack the active path runs. `None` while a turn granted at a
    /// rest, a burst or a swing's window alone keeps the enemy in it.
    pub path: Option<PathAttack>,
}

impl AttackUnderway {
    /// Whether this is `attack`, its release begun and a clip moment ahead: its
    /// turn stands until then, even with its target gone.
    pub fn keeps_turn_of(&self, attack: u16) -> bool {
        self.path
            .is_some_and(|path| path.moment_ahead && path.attack == attack)
    }
}

/// How far the active path is into its marked attack.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathAttack {
    /// The attack's index in the brain graph's `attacks`.
    pub attack: u16,
    /// The path it began on. Entered again, it begins the next attack.
    pub began: SeatedPath,
    /// Its release has begun: it runs to its end with or without its turn.
    pub released: bool,
    /// Its release has a clip moment ahead.
    pub moment_ahead: bool,
}

/// A root-to-leaf activity path, by index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeatedPath {
    path: [usize; MAX_BEHAVIOR_NESTING_DEPTH],
    len: usize,
}

impl SeatedPath {
    /// The path `brain` is seated on.
    pub fn of(brain: &BrainComponent) -> Self {
        let active = brain.active_path();
        let mut path = [0; MAX_BEHAVIOR_NESTING_DEPTH];
        path[..active.len()].copy_from_slice(active);
        Self {
            path,
            len: active.len(),
        }
    }
}
