//! Bound trigger commands and their fixed-tick execution.
//! Governing context: `context/lib/development_guide.md` §4.3; `context/lib/scripting.md` §12.

mod held;
mod npc_commands;

use postretro_entities::components::projectile_trap::TrapRequest;
use postretro_entities::{
    ComponentKind, EntityId, EntityRegistry, GroupTarget, MoverCommand, ScriptCtx, SlotTable,
    SlotValue,
};
use postretro_foundation::{BindingScope, BoundProgram, IrValue, eval_value};
use postretro_scripting_core::group_resolution::{group_commands_apply_here, resolve_group};
use postretro_scripting_core::ir_scopes::DispatchScope;
use postretro_scripting_core::store_bridge::{apply_store_slot_batch, validate_slot_value};

use crate::attack_pools::AttackPoolVerb;
use crate::health::reactions::{self as health_reactions, ApplyDamageArgs};
use crate::item_spawner::fire_item_spawn_member;
use crate::mover_commands::{MoverCommandDiagnostics, apply_mover_command_to_targets};
use crate::scripting::reactions::animation::{self as animation_reactions, SetAnimationStateArgs};
use crate::scripting::reactions::npc_state::{UpdateNpcStateArgs, apply_update_npc_state_to_brain};
use crate::spawner::{SpawnContext, spawn_from_spawner_member, spawn_from_spawner_tag};
use crate::trigger_system::{arm_trigger_targets, disarm_trigger_targets};

/// The closed set of trigger work allowed in the VM-free fixed-tick seam.
/// `Tag` targets mirror named primitive dispatch; `Group` targets resolve their
/// kind through the shared group resolver; `Entity` targets preserve a
/// directly-owned sequenced step without performing a reaction-name lookup.
#[derive(Debug, Clone)]
pub(crate) enum BoundTriggerCommand {
    SetLifeState {
        target: BoundTarget,
        state_id: u8,
    },
    Respawn {
        target: BoundTarget,
        health: Option<f32>,
        state: Option<String>,
    },
    Mover {
        target: BoundTarget,
        command: MoverCommand,
    },
    Damage {
        target: BoundTarget,
        args: ApplyDamageArgs,
    },
    GrantHealth {
        target: BoundTarget,
        amount: f32,
    },
    GrantResource {
        target: BoundTarget,
        resource: String,
        amount: f32,
    },
    TakeResource {
        target: BoundTarget,
        resource: String,
        amount: f32,
    },
    /// `grantLayer`: the layer name is checked against the vocabulary at
    /// install, so a bound command always names a declared layer.
    GrantLayer {
        target: BoundTarget,
        layer: String,
        amount: Option<f32>,
    },
    /// `applyStatus`: the status name, resolved against the vocabulary when
    /// it executes so a hot reload that reorders statuses never retargets it.
    ApplyStatus {
        target: BoundTarget,
        status: String,
    },
    ClearStatus {
        target: BoundTarget,
        status: String,
    },
    /// `transact`: each player it reaches asks for the transaction in turn, so
    /// the second finds what the first left.
    Transact {
        target: BoundTarget,
        transaction: String,
    },
    Arm {
        target: BoundTarget,
    },
    Disarm {
        target: BoundTarget,
    },
    TeleporterArmed {
        target: BoundTarget,
        armed: bool,
    },
    /// `armSeam` / `disarmSeam`: queued host-only for the next tick, like a
    /// teleporter change.
    SeamArmed {
        target: BoundTarget,
        armed: bool,
    },
    /// A ghost-link member step, validated at bind; queued host-only for the
    /// next tick like a teleporter change.
    GhostLink {
        target: BoundTarget,
        command: postretro_foundation::GhostLinkCommand,
    },
    StoreSlot {
        slot: String,
        value: BoundStoreValue,
    },
    AddOwnerSlot {
        target: BoundTarget,
        slot: String,
        delta: f32,
    },
    AnimationState {
        target: BoundTarget,
        state: String,
    },
    UpdateNpcState {
        target: BoundTarget,
        aggro: Option<bool>,
    },
    /// `equipNpc` / `wieldNpc`: host-only. Subjects are captured when the
    /// command executes; the request applies at the next tick's start, in
    /// reaction order, whatever source issued it.
    NpcEquipment {
        target: BoundTarget,
        request: postretro_entities::NpcEquipmentRequestKind,
    },
    Spawn {
        target: BoundTarget,
    },
    /// An item point's `fire()`, by its member or as `on.itemSpawn`.
    ItemSpawnFire {
        target: BoundTarget,
    },
    /// A trap member step: host-only; queues a request for the next trap
    /// stage, this tick's when a trigger or teleport issues it.
    Trap {
        target: BoundTarget,
        request: TrapRequest,
    },
    /// An attack-pool member step: host-only; queues a request for the drain
    /// before the next AI tick, this tick's when a trigger issues it.
    AttackPool {
        target: BoundTarget,
        verb: AttackPoolVerb,
    },
}

/// The trigger-owned form of a `setState` value. Literal writes keep the
/// pre-existing fast path; inline IR is bound once while the level installs and
/// runs against the live store only at the tick write point.
#[derive(Debug, Clone)]
pub(crate) enum BoundStoreValue {
    Literal(SlotValue),
    Ir(BoundProgram<DispatchScope>),
}

#[derive(Debug, Clone)]
pub(crate) enum BoundTarget {
    /// Raw kindless tag: every tagged `Transform` entity at application.
    Tag(String),
    /// `npcs({ tag? })` / `players()`: resolved at application through
    /// `resolve_group`, never as a kindless tag scan — an npc group must not
    /// reach a pawn carrying the same tag. Host / single player only.
    Group(GroupTarget),
    Entity(EntityId),
    Activators,
    FiredTrigger,
    FiredTeleporter,
    /// `on.seam`: the level seam whose event fired.
    FiredSeam,
    /// `on.itemSpawn`: the item point whose item was taken.
    FiredItemSpawn,
    /// `on.player`: the pawn of the player a player event fires for.
    EventPlayer,
}

#[derive(Debug, Clone, Default)]
pub struct TriggerFireContext {
    pub fired_trigger: Option<EntityId>,
    pub fired_teleporter: Option<EntityId>,
    /// The seam whose event fired; `None` on every other fire.
    pub fired_seam: Option<EntityId>,
    /// The item point whose item was taken; `None` on every other fire.
    pub fired_item_spawn: Option<EntityId>,
    /// One authoritative player produces each fire. Keeping that identity as
    /// an option lets command dispatch borrow it instead of cloning a vector
    /// for every command in the fixed-tick path.
    pub activator: Option<EntityId>,
    /// Everyone inside a seam whose door tells of its wait: `on.activators`
    /// there. Empty on every other fire.
    pub seam_players: Vec<EntityId>,
    pub occupancy: usize,
    /// The event player's pawn on a player-event fire; `None` on every
    /// trigger fire, so `on.player` never resolves under a trigger.
    pub event_player: Option<EntityId>,
}

enum ResolvedTargets<'a> {
    Borrowed(&'a [EntityId]),
    Single(EntityId),
    Owned(Vec<EntityId>),
}

impl ResolvedTargets<'_> {
    fn as_slice(&self) -> &[EntityId] {
        match self {
            Self::Borrowed(targets) => targets,
            Self::Single(target) => std::slice::from_ref(target),
            Self::Owned(targets) => targets,
        }
    }
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BoundTriggerCommandKind {
    SetLifeState,
    Respawn,
    Mover,
    Damage,
    GrantHealth,
    GrantResource,
    TakeResource,
    GrantLayer,
    ApplyStatus,
    ClearStatus,
    Transact,
    Arm,
    Disarm,
    TeleporterArmed,
    SeamArmed,
    GhostLink,
    StoreSlot,
    AddOwnerSlot,
    AnimationState,
    UpdateNpcState,
    NpcEquipment,
    Spawn,
    ItemSpawnFire,
    Trap,
    AttackPool,
}

impl BoundTriggerCommand {
    /// Whether executing this command can publish an impact dispatch, so an
    /// in-tick caller evaluates right after it.
    pub(crate) fn produces_impacts(&self) -> bool {
        matches!(self, Self::Damage { .. })
    }

    pub(crate) fn execute(
        &self,
        registry: &mut EntityRegistry,
        slot_table: &mut SlotTable,
        command_diagnostics: &MoverCommandDiagnostics,
        spawn_context: &SpawnContext,
        fire_context: &TriggerFireContext,
    ) {
        match self {
            Self::StoreSlot { slot, value } => {
                let BoundStoreValue::Literal(value) = value else {
                    unreachable!("IR-valued trigger setState must execute with a ScriptCtx");
                };
                if slot_table
                    .get(slot)
                    .is_some_and(|record| record.schema.per_owner)
                {
                    log::warn!(
                        "[Trigger] setState rejects per-owner slot `{slot}` at execution time"
                    );
                    return;
                }
                if let Err(error) =
                    apply_store_slot_batch(slot_table, &[(slot.clone(), value.clone())])
                {
                    log::warn!("[Trigger] setState binding for `{slot}` failed: {error}");
                }
            }
            Self::AddOwnerSlot {
                target,
                slot,
                delta,
            } => Self::apply_owner_slot_delta(
                registry,
                slot_table,
                target,
                slot,
                *delta,
                fire_context,
            ),
            _ => self.execute_non_store(registry, command_diagnostics, spawn_context, fire_context),
        }
    }

    pub(crate) fn execute_with_script_ctx(
        &self,
        registry: &mut EntityRegistry,
        script_ctx: &ScriptCtx,
        dispatch_scope: &mut DispatchScope,
        command_diagnostics: &MoverCommandDiagnostics,
        spawn_context: &SpawnContext,
        fire_context: &TriggerFireContext,
    ) {
        if let Some(group) = self.group_target()
            && !group_commands_apply_here(script_ctx)
        {
            // Trigger ticks run only on the host / single-player simulation
            // path today; this keeps the group role rule true by construction
            // should a client ever apply bound commands.
            log::debug!(
                "[Trigger] group command on kind '{}' is host-only; skipped on this client",
                group.kind.as_wire()
            );
            return;
        }
        if self.waits(registry) {
            self.keep(script_ctx, command_diagnostics, spawn_context, fire_context);
            return;
        }
        match self {
            Self::SetLifeState { target, state_id } => {
                if !group_commands_apply_here(script_ctx) {
                    return;
                }
                let targets = target.resolve(registry, fire_context);
                let data = script_ctx.data_registry.borrow();
                if let Some(state) = data.life_state_names.get(usize::from(*state_id)) {
                    crate::life_state_commands::set_life_state(
                        script_ctx,
                        registry,
                        targets.as_slice(),
                        state,
                    );
                }
            }

            Self::Respawn {
                target,
                health,
                state,
            } => {
                let targets = target.resolve(registry, fire_context);
                crate::respawn_commands::enqueue_respawns(
                    script_ctx,
                    registry,
                    targets.as_slice(),
                    *health,
                    state.as_deref(),
                );
            }
            Self::Transact {
                target,
                transaction,
            } => {
                let targets = target.resolve(registry, fire_context);
                for &pawn in targets.as_slice() {
                    crate::transactions::transact(registry, script_ctx, pawn, transaction);
                }
            }
            Self::Trap { .. } | Self::AttackPool { .. } | Self::NpcEquipment { .. }
                if !group_commands_apply_here(script_ctx) =>
            {
                // Every trap, attack-pool and equipment step is host-only; a
                // client latches and queues nothing.
            }
            Self::TeleporterArmed { target, armed } => {
                let targets = target.resolve(registry, fire_context);
                crate::teleporter_commands::enqueue_teleporter_mutations(
                    script_ctx,
                    registry,
                    targets.as_slice(),
                    *armed,
                );
            }
            Self::SeamArmed { target, armed } => {
                let targets = target.resolve(registry, fire_context);
                crate::seam_commands::enqueue_seam_mutations(
                    script_ctx,
                    registry,
                    targets.as_slice(),
                    *armed,
                );
            }
            Self::GhostLink { target, command } => {
                let targets = target.resolve(registry, fire_context);
                crate::ghost_link_commands::enqueue_ghost_link_commands(
                    script_ctx,
                    registry,
                    targets.as_slice(),
                    *command,
                );
            }
            Self::StoreSlot { slot, value } => match value {
                BoundStoreValue::Literal(value) => {
                    let mut slot_table = script_ctx.slot_table.borrow_mut();
                    if slot_table
                        .get(slot)
                        .is_some_and(|record| record.schema.per_owner)
                    {
                        log::warn!(
                            "[Trigger] setState rejects per-owner slot `{slot}` at execution time"
                        );
                        return;
                    }
                    if let Err(error) =
                        apply_store_slot_batch(&mut slot_table, &[(slot.clone(), value.clone())])
                    {
                        log::warn!("[Trigger] setState binding for `{slot}` failed: {error}");
                    }
                }
                BoundStoreValue::Ir(program) => {
                    if fire_context.fired_teleporter.is_none()
                        && fire_context.fired_seam.is_none()
                        && fire_context.fired_item_spawn.is_none()
                        && let Err(error) = dispatch_scope
                            .seed("@occupancy", IrValue::Number(fire_context.occupancy as f32))
                    {
                        log::warn!("[Trigger] failed to seed @occupancy: {error:?}");
                        return;
                    }
                    dispatch_scope.seed_event_player(registry, fire_context.event_player);
                    let value = eval_value(program, dispatch_scope);
                    if dispatch_scope.take_missing_event_player_value() {
                        log::warn!(
                            "[Scripting] setState for `{slot}` reads a value the event player has no source for; skipping"
                        );
                        return;
                    }
                    if let Some(output) = &program.output {
                        dispatch_scope.write(output, value);
                    }
                }
            },
            Self::AddOwnerSlot {
                target,
                slot,
                delta,
            } => {
                if !script_ctx.owner_slot_writes_enabled.get() {
                    return;
                }
                let mut slot_table = script_ctx.slot_table.borrow_mut();
                Self::apply_owner_slot_delta(
                    registry,
                    &mut slot_table,
                    target,
                    slot,
                    *delta,
                    fire_context,
                );
            }
            _ => self.execute_non_store(registry, command_diagnostics, spawn_context, fire_context),
        }
    }

    fn apply_owner_slot_delta(
        registry: &EntityRegistry,
        slot_table: &mut SlotTable,
        target: &BoundTarget,
        slot: &str,
        delta: f32,
        fire_context: &TriggerFireContext,
    ) {
        let targets = target.resolve(registry, fire_context);
        if targets.as_slice().is_empty() {
            return;
        }
        for &pawn in targets.as_slice() {
            let Some(seat) = registry.seat_for_pawn(pawn) else {
                log::warn!("[Trigger] addSlot target {pawn:?} has no player seat; skipping");
                continue;
            };
            let Some(record) = slot_table.get_mut(slot) else {
                debug_assert!(false, "bound addSlot `{slot}` disappeared before execution");
                return;
            };
            let Some(SlotValue::Number(current)) = record.per_seat_value(seat) else {
                log::warn!("[Trigger] addSlot requires numeric slot `{slot}`; skipping");
                return;
            };
            match validate_slot_value(slot, &record.schema, SlotValue::Number(*current + delta)) {
                Ok(next) => record.set_per_seat_value(seat, next),
                Err(error) => log::warn!(
                    "[Trigger] addSlot for `{slot}` failed validation; skipping: {error}"
                ),
            }
        }
    }

    fn execute_non_store(
        &self,
        registry: &mut EntityRegistry,
        command_diagnostics: &MoverCommandDiagnostics,
        spawn_context: &SpawnContext,
        fire_context: &TriggerFireContext,
    ) {
        match self {
            Self::SetLifeState { .. } => {
                log::warn!("[LifeState] bound command requires a live ScriptCtx; skipping")
            }
            Self::Respawn { .. } => {
                log::warn!("[Respawn] bound command requires a live ScriptCtx queue; skipping")
            }
            Self::Transact { .. } => {
                log::warn!("[Settlement] bound command requires a live ScriptCtx; skipping")
            }
            Self::Mover { target, command } => apply_mover_command_to_targets(
                registry,
                target.resolve(registry, fire_context).as_slice(),
                command,
                command_diagnostics,
            ),
            Self::Damage { target, args } => {
                let targets = target.resolve(registry, fire_context);
                if let Err(error) = health_reactions::dispatch(registry, targets.as_slice(), args) {
                    log::warn!("[Trigger] applyDamage binding failed: {error}");
                }
            }
            Self::GrantHealth { target, amount } => {
                let targets = target.resolve(registry, fire_context);
                for &target in targets.as_slice() {
                    let _ = postretro_entities::components::grant::grant_health(
                        registry, target, *amount,
                    );
                }
            }
            Self::GrantResource {
                target,
                resource,
                amount,
            } => {
                let targets = target.resolve(registry, fire_context);
                for &target in targets.as_slice() {
                    let _ = postretro_entities::components::grant::grant_resource(
                        registry, target, resource, *amount,
                    );
                }
            }
            Self::TakeResource {
                target,
                resource,
                amount,
            } => {
                let targets = target.resolve(registry, fire_context);
                for &target in targets.as_slice() {
                    let _ = postretro_entities::components::grant::take_resource(
                        registry, target, resource, *amount,
                    );
                }
            }
            Self::GrantLayer {
                target,
                layer,
                amount,
            } => {
                let targets = target.resolve(registry, fire_context);
                for &target in targets.as_slice() {
                    let _ = postretro_entities::components::grant::grant_layer(
                        registry, target, layer, *amount,
                    );
                }
            }
            Self::ApplyStatus { target, status } => {
                let targets = target.resolve(registry, fire_context);
                crate::status_commands::apply_status_to(registry, targets.as_slice(), status);
            }
            Self::ClearStatus { target, status } => {
                let targets = target.resolve(registry, fire_context);
                crate::status_commands::clear_status_on(registry, targets.as_slice(), status);
            }
            Self::Arm { target } => arm_trigger_targets(
                registry,
                target.resolve(registry, fire_context).as_slice(),
                command_diagnostics,
            ),
            Self::Disarm { target } => disarm_trigger_targets(
                registry,
                target.resolve(registry, fire_context).as_slice(),
                command_diagnostics,
            ),
            Self::AnimationState { target, state } => {
                let targets = target.resolve(registry, fire_context);
                if let Err(error) = animation_reactions::dispatch(
                    registry,
                    targets.as_slice(),
                    &SetAnimationStateArgs {
                        state: state.clone(),
                    },
                ) {
                    log::warn!("[Trigger] setAnimationState binding failed: {error}");
                }
            }
            Self::UpdateNpcState { target, aggro } => {
                npc_commands::apply_npc_state(registry, target, *aggro);
            }
            Self::NpcEquipment { target, request } => {
                let targets = target.resolve(registry, fire_context);
                crate::scripting::reactions::npc_equipment::queue_request(
                    registry,
                    targets.as_slice(),
                    request.clone(),
                );
            }
            Self::Spawn { target } => match target {
                BoundTarget::Tag(tag) => spawn_from_spawner_tag(registry, tag, spawn_context),
                // A spawner member step: this spawner only, generation-checked
                // like every member step (a stale id warn-skips in `resolve`).
                BoundTarget::Entity(_) => {
                    if let Some(&id) = target.resolve(registry, fire_context).as_slice().first() {
                        spawn_from_spawner_member(registry, id, spawn_context);
                    }
                }
                BoundTarget::Group(_)
                | BoundTarget::Activators
                | BoundTarget::FiredTrigger
                | BoundTarget::FiredTeleporter
                | BoundTarget::FiredSeam
                | BoundTarget::FiredItemSpawn
                | BoundTarget::EventPlayer => {
                    log::warn!(
                        "[Trigger] spawnFromSpawner requires a spawner member or tag target; skipping"
                    );
                }
            },
            Self::ItemSpawnFire { target } => {
                for &id in target.resolve(registry, fire_context).as_slice() {
                    fire_item_spawn_member(registry, id, spawn_context);
                }
            }
            Self::Trap { target, request } => match target {
                BoundTarget::Entity(_) => {
                    if let Some(&id) = target.resolve(registry, fire_context).as_slice().first() {
                        crate::traps::issue_trap_request(registry, id, *request);
                    }
                }
                _ => log::warn!("[Trigger] a trap step requires a trap member target; skipping"),
            },
            Self::AttackPool { target, verb } => match target {
                BoundTarget::Entity(_) => {
                    if let Some(&id) = target.resolve(registry, fire_context).as_slice().first() {
                        crate::attack_pools::issue_attack_pool_request(registry, id, *verb);
                    }
                }
                _ => log::warn!(
                    "[Trigger] an attack-pool step requires an attack pool member target; skipping"
                ),
            },
            Self::TeleporterArmed { .. } => {
                log::warn!("[Teleport] bound command requires a live ScriptCtx queue; skipped")
            }
            Self::SeamArmed { .. } => {
                log::warn!("[Seam] bound command requires a live ScriptCtx queue; skipped")
            }
            Self::GhostLink { .. } => {
                log::warn!("[Ghost] bound command requires a live ScriptCtx queue; skipped")
            }
            Self::StoreSlot { .. } | Self::AddOwnerSlot { .. } => {
                unreachable!("store slots execute through their store path")
            }
        }
    }

    /// Whom this command addresses. Store writes carry no target.
    fn target(&self) -> Option<&BoundTarget> {
        match self {
            Self::SetLifeState { target, .. }
            | Self::Respawn { target, .. }
            | Self::Mover { target, .. }
            | Self::Damage { target, .. }
            | Self::GrantHealth { target, .. }
            | Self::GrantResource { target, .. }
            | Self::TakeResource { target, .. }
            | Self::GrantLayer { target, .. }
            | Self::ApplyStatus { target, .. }
            | Self::ClearStatus { target, .. }
            | Self::Transact { target, .. }
            | Self::Arm { target }
            | Self::Disarm { target }
            | Self::TeleporterArmed { target, .. }
            | Self::SeamArmed { target, .. }
            | Self::GhostLink { target, .. }
            | Self::AddOwnerSlot { target, .. }
            | Self::AnimationState { target, .. }
            | Self::UpdateNpcState { target, .. }
            | Self::NpcEquipment { target, .. }
            | Self::Spawn { target }
            | Self::ItemSpawnFire { target }
            | Self::Trap { target, .. }
            | Self::AttackPool { target, .. } => Some(target),
            Self::StoreSlot { .. } => None,
        }
    }

    /// The group this command addresses, if any.
    fn group_target(&self) -> Option<&GroupTarget> {
        match self.target()? {
            BoundTarget::Group(group) => Some(group),
            _ => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn kind(&self) -> BoundTriggerCommandKind {
        match self {
            Self::SetLifeState { .. } => BoundTriggerCommandKind::SetLifeState,
            Self::Respawn { .. } => BoundTriggerCommandKind::Respawn,
            Self::Mover { .. } => BoundTriggerCommandKind::Mover,
            Self::Damage { .. } => BoundTriggerCommandKind::Damage,
            Self::GrantHealth { .. } => BoundTriggerCommandKind::GrantHealth,
            Self::GrantResource { .. } => BoundTriggerCommandKind::GrantResource,
            Self::TakeResource { .. } => BoundTriggerCommandKind::TakeResource,
            Self::GrantLayer { .. } => BoundTriggerCommandKind::GrantLayer,
            Self::ApplyStatus { .. } => BoundTriggerCommandKind::ApplyStatus,
            Self::ClearStatus { .. } => BoundTriggerCommandKind::ClearStatus,
            Self::Transact { .. } => BoundTriggerCommandKind::Transact,
            Self::Arm { .. } => BoundTriggerCommandKind::Arm,
            Self::Disarm { .. } => BoundTriggerCommandKind::Disarm,
            Self::TeleporterArmed { .. } => BoundTriggerCommandKind::TeleporterArmed,
            Self::SeamArmed { .. } => BoundTriggerCommandKind::SeamArmed,
            Self::GhostLink { .. } => BoundTriggerCommandKind::GhostLink,
            Self::StoreSlot { .. } => BoundTriggerCommandKind::StoreSlot,
            Self::AddOwnerSlot { .. } => BoundTriggerCommandKind::AddOwnerSlot,
            Self::AnimationState { .. } => BoundTriggerCommandKind::AnimationState,
            Self::UpdateNpcState { .. } => BoundTriggerCommandKind::UpdateNpcState,
            Self::NpcEquipment { .. } => BoundTriggerCommandKind::NpcEquipment,
            Self::Spawn { .. } => BoundTriggerCommandKind::Spawn,
            Self::ItemSpawnFire { .. } => BoundTriggerCommandKind::ItemSpawnFire,
            Self::Trap { .. } => BoundTriggerCommandKind::Trap,
            Self::AttackPool { .. } => BoundTriggerCommandKind::AttackPool,
        }
    }
}

impl BoundTarget {
    fn resolve<'a>(
        &self,
        registry: &EntityRegistry,
        fire_context: &'a TriggerFireContext,
    ) -> ResolvedTargets<'a> {
        match self {
            Self::Tag(tag) => ResolvedTargets::Owned(
                registry
                    .query_by_component_and_tag(ComponentKind::Transform, Some(tag))
                    .map(|(id, _)| id)
                    .collect(),
            ),
            // Same per-command target vector a tag scan allocates.
            Self::Group(group) => ResolvedTargets::Owned(resolve_group(registry, group)),
            Self::Entity(id) => {
                if registry.exists(*id) {
                    ResolvedTargets::Single(*id)
                } else {
                    log::warn!(
                        "[Trigger] sequenced binding target {id:?} no longer exists; skipping"
                    );
                    ResolvedTargets::Borrowed(&[])
                }
            }
            Self::Activators => ResolvedTargets::Borrowed(match &fire_context.activator {
                Some(player) => std::slice::from_ref(player),
                None => &fire_context.seam_players,
            }),
            Self::FiredTrigger => ResolvedTargets::Borrowed(fire_context.fired_trigger.as_slice()),
            Self::FiredTeleporter => {
                ResolvedTargets::Borrowed(fire_context.fired_teleporter.as_slice())
            }
            Self::FiredSeam => ResolvedTargets::Borrowed(fire_context.fired_seam.as_slice()),
            Self::FiredItemSpawn => {
                ResolvedTargets::Borrowed(fire_context.fired_item_spawn.as_slice())
            }
            Self::EventPlayer => match fire_context.event_player {
                Some(pawn) if !registry.exists(pawn) => {
                    log::warn!(
                        "[Scripting] player event target {pawn:?} no longer exists; skipping command"
                    );
                    ResolvedTargets::Borrowed(&[])
                }
                _ => ResolvedTargets::Borrowed(fire_context.event_player.as_slice()),
            },
        }
    }
}
