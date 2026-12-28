//! Commands issued to what a level holds still, kept until it is let go.
//! See: context/lib/scripting.md §12 (Commands to a held level)

use std::cell::RefCell;
use std::rc::Rc;

use crate::{
    EntityId, EntityRegistry, FireOrigin, GroupKind, GroupTarget, ScriptCtx,
    SystemCommandFireContext,
};

/// Whom a command addresses, before it is resolved to entities.
#[derive(Clone, Debug, PartialEq)]
pub enum CommandTarget {
    /// Every entity with the tag, whatever its kind.
    Tag(String),
    Group(GroupTarget),
    Entity(EntityId),
}

impl CommandTarget {
    /// Whether a command to this waits for the level to be let go. A tag may
    /// name placements still to spawn, and so may the NPC group; the players are
    /// whole. An entity that is gone is nothing to wait for.
    pub fn waits(&self, registry: &EntityRegistry) -> bool {
        registry.is_level_held()
            && match self {
                Self::Tag(_) => true,
                Self::Group(group) => match group.kind {
                    GroupKind::Npc => true,
                    GroupKind::Player => false,
                },
                Self::Entity(id) => registry.exists(*id) && registry.is_held(*id),
            }
    }
}

/// One command, as issued. Its target resolves when it runs.
pub enum HeldCommand {
    /// A reaction step, dispatched by its primitive's name.
    Step {
        primitive: String,
        target: CommandTarget,
        args: serde_json::Value,
        context: SystemCommandFireContext,
        /// Its place in its sequence, for a step on one entity: what it logs
        /// names it.
        index: Option<usize>,
    },
    /// A fixed tick's command, bound to all it needs.
    Bound(Box<dyn FnOnce(&ScriptCtx)>),
    /// The `onComplete` of a command issued before it, which runs once that did.
    FollowUp { event: String, origin: FireOrigin },
}

/// Commands to a held level's own things, in the order they were issued.
/// Whatever ends the level before it is let go drops them.
#[derive(Clone, Default)]
pub struct HeldCommands {
    issued: Rc<RefCell<Vec<HeldCommand>>>,
}

impl HeldCommands {
    pub fn push(&self, command: HeldCommand) {
        self.issued.borrow_mut().push(command);
    }

    /// All of them, for the one place that runs or drops them.
    pub fn take(&self) -> Vec<HeldCommand> {
        std::mem::take(&mut self.issued.borrow_mut())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn len(&self) -> usize {
        self.issued.borrow().len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_empty(&self) -> bool {
        self.issued.borrow().is_empty()
    }

    pub(crate) fn downgrade(&self) -> WeakHeldCommands {
        WeakHeldCommands {
            issued: Rc::downgrade(&self.issued),
        }
    }
}

/// A list that does not keep itself alive.
#[derive(Clone)]
pub(crate) struct WeakHeldCommands {
    issued: std::rc::Weak<RefCell<Vec<HeldCommand>>>,
}

impl WeakHeldCommands {
    pub(crate) fn upgrade(&self) -> Option<HeldCommands> {
        Some(HeldCommands {
            issued: self.issued.upgrade()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Transform;

    #[test]
    fn a_command_waits_when_it_may_reach_what_a_level_holds() {
        let mut registry = EntityRegistry::new();
        let placed = registry.spawn(Transform::default());
        let pawn = registry.spawn(Transform::default());
        registry.mark_local_player_pawn(pawn).unwrap();
        let gone = registry.spawn(Transform::default());
        registry.despawn(gone).unwrap();
        let group = |kind| CommandTarget::Group(GroupTarget { kind, tag: None });
        let cases = [
            (CommandTarget::Tag("door".into()), true),
            (group(GroupKind::Npc), true),
            (group(GroupKind::Player), false),
            (CommandTarget::Entity(placed), true),
            (CommandTarget::Entity(pawn), false),
            (CommandTarget::Entity(gone), false),
        ];
        assert!(cases.iter().all(|(target, _)| !target.waits(&registry)));

        registry.hold_level();
        for (target, waits) in cases {
            assert_eq!(target.waits(&registry), waits, "{target:?}");
        }
    }
}
