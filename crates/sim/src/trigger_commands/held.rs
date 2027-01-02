//! Bound commands to what a level holds still: kept as issued, with all they
//! need to run once it is let go.
//! See: context/lib/scripting.md §12 (Commands to a held level)

use postretro_entities::{CommandTarget, EntityRegistry, HeldCommand, ScriptCtx};
use postretro_scripting_core::ir_scopes::DispatchScope;

use super::{BoundTarget, BoundTriggerCommand, TriggerFireContext};
use crate::mover_commands::MoverCommandDiagnostics;
use crate::spawner::SpawnContext;

impl BoundTarget {
    /// Whom this addresses, unless the fire itself says: nothing a level holds
    /// fires, so a fire in a hold names players alone.
    fn command_target(&self) -> Option<CommandTarget> {
        match self {
            Self::Tag(tag) => Some(CommandTarget::Tag(tag.clone())),
            Self::Group(group) => Some(CommandTarget::Group(group.clone())),
            Self::Entity(id) => Some(CommandTarget::Entity(*id)),
            Self::Activators
            | Self::FiredTrigger
            | Self::FiredTeleporter
            | Self::FiredSeam
            | Self::FiredItemSpawn
            | Self::EventPlayer => None,
        }
    }
}

impl BoundTriggerCommand {
    /// Whether this command waits for the level to be let go.
    pub(super) fn waits(&self, registry: &EntityRegistry) -> bool {
        registry.is_level_held()
            && self
                .may_wait_for()
                .is_some_and(|target| target.waits(registry))
    }

    /// The target that decides whether this command waits. A store write has
    /// none: it reaches the store or a player's own slots, never what a level
    /// holds.
    pub(crate) fn may_wait_for(&self) -> Option<CommandTarget> {
        if matches!(self, Self::AddOwnerSlot { .. }) {
            return None;
        }
        self.target().and_then(BoundTarget::command_target)
    }

    pub(super) fn keep(
        &self,
        script_ctx: &ScriptCtx,
        command_diagnostics: &MoverCommandDiagnostics,
        spawn_context: &SpawnContext,
        fire_context: &TriggerFireContext,
    ) {
        let command = self.clone();
        let command_diagnostics = command_diagnostics.clone();
        let spawn_context = spawn_context.clone();
        let fire_context = fire_context.clone();
        script_ctx
            .held_commands
            .push(HeldCommand::Bound(Box::new(move |script_ctx| {
                command.execute_with_script_ctx(
                    &mut script_ctx.registry.borrow_mut(),
                    script_ctx,
                    // For store writes alone, and those never wait.
                    &mut DispatchScope::script(script_ctx.clone(), &[]),
                    &command_diagnostics,
                    &spawn_context,
                    &fire_context,
                );
            })));
    }
}

#[cfg(test)]
mod tests {
    use postretro_entities::{GroupKind, GroupTarget, Transform};

    use super::super::BoundTriggerCommandKind as Kind;
    use super::*;
    use crate::health::reactions::ApplyDamageArgs;

    /// What a command does while its level is held.
    #[derive(Debug, PartialEq, Eq)]
    enum Answer {
        AtOnce,
        /// It waits when `CommandTarget::waits` says so of whom it addresses.
        ByTarget,
    }

    /// Every kind a tick runs. A new one does not compile until it is here.
    fn bound(kind: Kind) -> Answer {
        match kind {
            Kind::StoreSlot | Kind::AddOwnerSlot => Answer::AtOnce,
            Kind::SetLifeState
            | Kind::Respawn
            | Kind::Mover
            | Kind::Damage
            | Kind::GrantHealth
            | Kind::GrantResource
            | Kind::TakeResource
            | Kind::GrantLayer
            | Kind::ApplyStatus
            | Kind::ClearStatus
            | Kind::Transact
            | Kind::Arm
            | Kind::Disarm
            | Kind::TeleporterArmed
            | Kind::SeamArmed
            | Kind::GhostLink
            | Kind::AnimationState
            | Kind::UpdateNpcState
            | Kind::NpcEquipment
            | Kind::Spawn
            | Kind::ItemSpawnFire
            | Kind::Trap
            | Kind::AttackPool => Answer::ByTarget,
        }
    }

    fn on(target: BoundTarget) -> [BoundTriggerCommand; 3] {
        [
            BoundTriggerCommand::Damage {
                target: target.clone(),
                args: ApplyDamageArgs {
                    amount: 1.0,
                    damage_type: None,
                },
            },
            BoundTriggerCommand::GrantHealth {
                target: target.clone(),
                amount: 1.0,
            },
            BoundTriggerCommand::AddOwnerSlot {
                target,
                slot: "keys".into(),
                delta: 1.0,
            },
        ]
    }

    /// Production change this catches: a kind that waits or applies at once
    /// whatever its target, or a target read the other way.
    #[test]
    fn a_bound_command_waits_by_whom_it_addresses() {
        let ctx = ScriptCtx::new();
        let mut registry = ctx.registry.borrow_mut();
        let placed = registry.spawn(Transform::default());
        let pawn = registry.spawn(Transform::default());
        registry.mark_local_player_pawn(pawn).unwrap();
        let group = |kind| BoundTarget::Group(GroupTarget { kind, tag: None });
        let targets = [
            (BoundTarget::Tag("door".into()), true),
            (BoundTarget::Entity(placed), true),
            (group(GroupKind::Npc), true),
            (group(GroupKind::Player), false),
            (BoundTarget::Entity(pawn), false),
            (BoundTarget::EventPlayer, false),
        ];
        for (target, _) in &targets {
            assert!(on(target.clone()).iter().all(|it| !it.waits(&registry)));
        }
        registry.hold_level();
        for (target, waits) in targets {
            for command in on(target.clone()) {
                let expected = waits && bound(command.kind()) == Answer::ByTarget;
                assert_eq!(command.waits(&registry), expected, "{command:?}");
            }
        }
    }
}
