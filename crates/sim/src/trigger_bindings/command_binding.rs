//! Lower one consequential primitive or sequence step into a validated
//! fixed-tick `BoundTriggerCommand`.
//! See: context/lib/scripting.md §12

use postretro_entities::{MoverCommand, ScriptCtx, SlotTable};
use postretro_foundation::{BakedIr, CURRENT_IR_VERSION, ir_node_from_json};
use postretro_scripting_core::data_descriptors::{
    PrimitiveDescriptor, SequenceStep, SequenceTarget,
};
use postretro_scripting_core::ir::bind;
use postretro_scripting_core::ir_scopes::DispatchScope;
use postretro_scripting_core::store_bridge::{json_value_for_slot, validate_slot_value};
use serde::Deserialize;

use super::TRIGGER_EVENT_INPUTS;
use crate::grant::{GrantHealthArgs, GrantLayerArgs, ResourceReactionArgs};
use crate::health::reactions::ApplyDamageArgs;
use crate::mover_commands::MoverSetSpinRateArgs;
use crate::scripting::reactions::animation::SetAnimationStateArgs;
use crate::trigger_commands::{BoundStoreValue, BoundTarget, BoundTriggerCommand};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SetStateArgs {
    slot: String,
    value: serde_json::Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddSlotArgs {
    slot: String,
    delta: f32,
}

#[derive(Debug, Deserialize)]
struct MoverGoToPathNodeArgs {
    node: String,
}

/// Which in-tick source a command binds for. It decides the dispatch scope a
/// runtime `setState` value binds against: only a player event publishes
/// `byPlayer(on.player)` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BindSite {
    Trigger,
    PlayerEvent,
    Teleport,
    /// A level seam's event: publishes `activators` and `seam`, no
    /// dispatch input, as a teleport event does.
    Seam,
    /// An item point's `taken`: publishes `activators` and `itemSpawn`, and no
    /// dispatch input either.
    ItemTaken,
}

pub(super) fn bind_primitive(
    primitive: &PrimitiveDescriptor,
    site: BindSite,
    slot_table: &SlotTable,
    script_ctx: Option<&ScriptCtx>,
) -> Option<BoundTriggerCommand> {
    if primitive.primitive == "setState"
        && (primitive.tag.is_some() || primitive.target.is_some() || primitive.kind.is_some())
    {
        log::warn!(
            "[Trigger] setState is system-targeted and cannot carry a target tag, group or sentinel; not binding"
        );
        return None;
    }
    // A group keeps its kind: lowering it to a kindless tag binding would hit
    // every tagged entity, a player pawn under an npc group included. A
    // tagless group is a complete target, so it never reads as "no target".
    let target = if let Some(group) = primitive.group_target() {
        Some(BoundTarget::Group(group))
    } else if let Some(sentinel) = primitive.target.as_deref() {
        match sentinel {
            "@activators" => Some(BoundTarget::Activators),
            "@trigger" => Some(BoundTarget::FiredTrigger),
            "@teleporter" => Some(BoundTarget::FiredTeleporter),
            "@seam" => Some(BoundTarget::FiredSeam),
            "@itemSpawn" => Some(BoundTarget::FiredItemSpawn),
            "@player" => Some(BoundTarget::EventPlayer),
            spelling => {
                log::warn!("[Trigger] illegal primitive target sentinel `{spelling}`; not binding");
                return None;
            }
        }
    } else {
        primitive
            .tag
            .as_deref()
            .map(|tag| BoundTarget::Tag(tag.to_string()))
    };
    bind_command_at(
        site,
        &primitive.primitive,
        target,
        &primitive.args,
        slot_table,
        script_ctx,
    )
}

pub(super) fn bind_sequence_step(
    step: &SequenceStep,
    site: BindSite,
    slot_table: &SlotTable,
    script_ctx: Option<&ScriptCtx>,
) -> Option<BoundTriggerCommand> {
    // A system step binds exactly as the same reaction does as a body.
    if matches!(step.id, SequenceTarget::System) {
        return bind_command_at(
            site,
            &step.primitive,
            None,
            &step.args,
            slot_table,
            script_ctx,
        );
    }
    if step.primitive == "setState" {
        log::warn!(
            "[Trigger] setState is system-targeted and cannot carry an entity target; not binding"
        );
        return None;
    }
    let target = Some(match &step.id {
        SequenceTarget::Entity(id) => BoundTarget::Entity(*id),
        SequenceTarget::Group(group) => BoundTarget::Group(group.clone()),
        SequenceTarget::Activators => BoundTarget::Activators,
        SequenceTarget::FiredTrigger => BoundTarget::FiredTrigger,
        SequenceTarget::FiredTeleporter => BoundTarget::FiredTeleporter,
        SequenceTarget::FiredSeam => BoundTarget::FiredSeam,
        SequenceTarget::FiredItemSpawn => BoundTarget::FiredItemSpawn,
        SequenceTarget::EventPlayer => BoundTarget::EventPlayer,
        // Control steps never bind to an in-tick command: `BoundTarget` has no
        // analogue for them. The amended `partition_direct_reaction` (Task 3)
        // routes a `Fire` to a `DeferredEvent` and a `Wait` plus its tail to the
        // residual before reaching here, so this arm is the belt-and-braces guard.
        // `System` only keeps the match exhaustive: system steps bind earlier in
        // this function.
        SequenceTarget::Wait | SequenceTarget::Fire | SequenceTarget::System => return None,
    });
    bind_command_at(
        site,
        &step.primitive,
        target,
        &step.args,
        slot_table,
        script_ctx,
    )
}

/// Test shorthand for [`bind_command_at`] at [`BindSite::Trigger`].
#[cfg(test)]
pub(super) fn bind_command(
    primitive: &str,
    target: Option<BoundTarget>,
    args: &serde_json::Value,
    slot_table: &SlotTable,
    script_ctx: Option<&ScriptCtx>,
) -> Option<BoundTriggerCommand> {
    bind_command_at(
        BindSite::Trigger,
        primitive,
        target,
        args,
        slot_table,
        script_ctx,
    )
}

/// Bind one consequential command for `site`'s in-tick source; the site picks
/// the dispatch scope a runtime `setState` value binds against.
pub(super) fn bind_command_at(
    site: BindSite,
    primitive: &str,
    target: Option<BoundTarget>,
    args: &serde_json::Value,
    slot_table: &SlotTable,
    script_ctx: Option<&ScriptCtx>,
) -> Option<BoundTriggerCommand> {
    let target_from_context = target;
    let target = |name: &str| {
        target_from_context.clone().or_else(|| {
            log::warn!("[Trigger] consequential primitive `{name}` has no target tag; not binding");
            None
        })
    };
    match primitive {
        "setLifeState" => {
            let state = args.get("state")?.as_str()?;
            let data = script_ctx?.data_registry.borrow();
            let Some(id) = data.life_state_names.iter().position(|name| name == state) else {
                log::error!("[LifeState] unknown state `{state}`; not binding");
                return None;
            };
            Some(BoundTriggerCommand::SetLifeState {
                target: target(primitive)?,
                state_id: id as u8,
            })
        }

        "respawn" => Some(BoundTriggerCommand::Respawn {
            target: target(primitive)?,
            health: crate::respawn_commands::respawn_health(args),
            state: args
                .get("state")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned),
        }),
        "moverStart" => Some(BoundTriggerCommand::Mover {
            target: target(primitive)?,
            command: MoverCommand::Start,
        }),
        "moverStop" => Some(BoundTriggerCommand::Mover {
            target: target(primitive)?,
            command: MoverCommand::Stop,
        }),
        "moverReverse" => Some(BoundTriggerCommand::Mover {
            target: target(primitive)?,
            command: MoverCommand::Reverse,
        }),
        "moverGoToPathNode" => {
            let args: MoverGoToPathNodeArgs = match serde_json::from_value(args.clone()) {
                Ok(args) => args,
                Err(error) => {
                    log::warn!(
                        "[Trigger] moverGoToPathNode has invalid args; not binding: {error}"
                    );
                    return None;
                }
            };
            Some(BoundTriggerCommand::Mover {
                target: target(primitive)?,
                command: MoverCommand::GoToPathNode(args.node),
            })
        }
        "moverSetSpinRate" => {
            let args: MoverSetSpinRateArgs = match serde_json::from_value(args.clone()) {
                Ok(args) => args,
                Err(error) => {
                    log::warn!("[Trigger] moverSetSpinRate has invalid args; not binding: {error}");
                    return None;
                }
            };
            Some(BoundTriggerCommand::Mover {
                target: target(primitive)?,
                command: MoverCommand::SetSpinRate(args.rate),
            })
        }
        "applyDamage" => {
            let args: ApplyDamageArgs =
                match serde_json::from_value::<ApplyDamageArgs>(args.clone()) {
                    Ok(args) if args.amount.is_finite() && args.amount >= 0.0 => args,
                    Ok(_) => {
                        log::warn!(
                            "[Trigger] applyDamage amount is negative or non-finite; not binding"
                        );
                        return None;
                    }
                    Err(error) => {
                        log::warn!("[Trigger] applyDamage has invalid args; not binding: {error}");
                        return None;
                    }
                };
            Some(BoundTriggerCommand::Damage {
                target: target(primitive)?,
                args,
            })
        }
        "grantHealth" => {
            let args: GrantHealthArgs =
                match serde_json::from_value::<GrantHealthArgs>(args.clone()) {
                    Ok(args) if args.amount.is_finite() => args,
                    Ok(_) => {
                        log::warn!("[Trigger] grantHealth amount is non-finite; not binding");
                        return None;
                    }
                    Err(error) => {
                        log::warn!("[Trigger] grantHealth has invalid args; not binding: {error}");
                        return None;
                    }
                };
            Some(BoundTriggerCommand::GrantHealth {
                target: target(primitive)?,
                amount: args.amount,
            })
        }
        "grantResource" | "takeResource" => {
            let args: ResourceReactionArgs =
                match serde_json::from_value::<ResourceReactionArgs>(args.clone()) {
                    Ok(args) if args.amount.is_finite() => args,
                    Ok(_) => {
                        log::warn!("[Trigger] {primitive} amount is non-finite; not binding");
                        return None;
                    }
                    Err(error) => {
                        log::warn!("[Trigger] {primitive} has invalid args; not binding: {error}");
                        return None;
                    }
                };
            let field = format!("{primitive}.resource");
            let resource = match args
                .resource
                .handle(&field)
                .and_then(|handle| handle.expect_resource().map(str::to_string))
            {
                Ok(resource) => resource,
                Err(error) => {
                    log::warn!(
                        "[Trigger] {primitive} has a bad resource reference; not binding: {error}"
                    );
                    return None;
                }
            };
            if let Some(ctx) = script_ctx
                && ctx
                    .data_registry
                    .borrow()
                    .resources
                    .index_of(&resource)
                    .is_none()
            {
                log::warn!(
                    "[Trigger] {primitive} references unregistered resource `{resource}`; not binding"
                );
                return None;
            }
            let target = target(primitive)?;
            Some(if primitive == "grantResource" {
                BoundTriggerCommand::GrantResource {
                    target,
                    resource,
                    amount: args.amount,
                }
            } else {
                BoundTriggerCommand::TakeResource {
                    target,
                    resource,
                    amount: args.amount,
                }
            })
        }
        crate::status_commands::APPLY_STATUS | crate::status_commands::CLEAR_STATUS => {
            let status = match crate::status_commands::status_name(primitive, args) {
                Ok(status) => status,
                Err(error) => {
                    log::warn!(
                        "[Trigger] {primitive} has a bad status reference; not binding: {error}"
                    );
                    return None;
                }
            };
            let target = target(primitive)?;
            Some(if primitive == crate::status_commands::APPLY_STATUS {
                BoundTriggerCommand::ApplyStatus { target, status }
            } else {
                BoundTriggerCommand::ClearStatus { target, status }
            })
        }
        "grantLayer" => {
            let args: GrantLayerArgs = match serde_json::from_value::<GrantLayerArgs>(args.clone())
            {
                Ok(args) if args.amount.is_none_or(f32::is_finite) => args,
                Ok(_) => {
                    log::warn!("[Trigger] grantLayer amount is non-finite; not binding");
                    return None;
                }
                Err(error) => {
                    log::warn!("[Trigger] grantLayer has invalid args; not binding: {error}");
                    return None;
                }
            };
            let layer = match args
                .layer
                .handle("grantLayer.layer")
                .and_then(|handle| handle.expect_layer().map(str::to_string))
            {
                Ok(layer) => layer,
                Err(error) => {
                    log::warn!(
                        "[Trigger] grantLayer has a bad layer reference; not binding: {error}"
                    );
                    return None;
                }
            };
            Some(BoundTriggerCommand::GrantLayer {
                target: target(primitive)?,
                layer,
                amount: args.amount,
            })
        }
        crate::transactions::TRANSACT => match crate::transactions::transaction_name(args) {
            Ok(transaction) => Some(BoundTriggerCommand::Transact {
                target: target(primitive)?,
                transaction,
            }),
            Err(error) => {
                log::warn!(
                    "[Trigger] transact has a bad transaction reference; not binding: {error}"
                );
                None
            }
        },
        "armTeleporter" | "disarmTeleporter" => Some(BoundTriggerCommand::TeleporterArmed {
            target: target(primitive)?,
            armed: primitive == "armTeleporter",
        }),
        "armSeam" | "disarmSeam" => Some(BoundTriggerCommand::SeamArmed {
            target: target(primitive)?,
            armed: primitive == "armSeam",
        }),
        primitive if postretro_foundation::is_ghost_link_primitive(primitive) => {
            match crate::ghost_link_commands::parse_ghost_link_command(primitive, args) {
                Ok(command) => Some(BoundTriggerCommand::GhostLink {
                    target: target(primitive)?,
                    command,
                }),
                Err(reason) => {
                    log::warn!("[Trigger] {primitive} has invalid args; not binding: {reason}");
                    None
                }
            }
        }
        "armTrigger" => Some(BoundTriggerCommand::Arm {
            target: target(primitive)?,
        }),
        "disarmTrigger" => Some(BoundTriggerCommand::Disarm {
            target: target(primitive)?,
        }),
        "setState" => bind_store_slot(args, site, slot_table, script_ctx),
        "addSlot" => {
            let args: AddSlotArgs = match serde_json::from_value::<AddSlotArgs>(args.clone()) {
                Ok(args) if args.delta.is_finite() => args,
                Ok(_) => {
                    log::warn!("[Trigger] addSlot delta must be finite; not binding");
                    return None;
                }
                Err(error) => {
                    log::warn!("[Trigger] addSlot has invalid args; not binding: {error}");
                    return None;
                }
            };
            let Some(record) = slot_table.get(&args.slot) else {
                log::warn!(
                    "[Trigger] addSlot references unknown slot `{}`; not binding",
                    args.slot
                );
                return None;
            };
            if !record.schema.per_owner {
                log::warn!(
                    "[Trigger] addSlot requires per-owner slot `{}`; not binding",
                    args.slot
                );
                return None;
            }
            if record.schema.slot_type != postretro_entities::SlotType::Number {
                log::warn!(
                    "[Trigger] addSlot requires numeric slot `{}`; not binding",
                    args.slot
                );
                return None;
            }
            if record.schema.readonly {
                log::warn!(
                    "[Trigger] addSlot rejects readonly slot `{}` at bind time",
                    args.slot
                );
                return None;
            }
            let Some(target) = target_from_context else {
                log::warn!(
                    "[Trigger] addSlot for slot `{}` has no target tag; not binding",
                    args.slot
                );
                return None;
            };
            Some(BoundTriggerCommand::AddOwnerSlot {
                target,
                slot: args.slot,
                delta: args.delta,
            })
        }
        "setAnimationState" => {
            let args: SetAnimationStateArgs = match serde_json::from_value(args.clone()) {
                Ok(args) => args,
                Err(error) => {
                    log::warn!(
                        "[Trigger] setAnimationState has invalid args; not binding: {error}"
                    );
                    return None;
                }
            };
            Some(BoundTriggerCommand::AnimationState {
                target: target(primitive)?,
                state: args.state,
            })
        }
        "updateNpcState" => super::npc_commands::bind_npc_state(target_from_context, args),
        "equipNpc" | "wieldNpc" => {
            super::npc_commands::bind_npc_equipment(primitive, target_from_context, args)
        }
        "fireTrap" | "startTrap" | "stopTrap" => {
            let Some(target @ BoundTarget::Entity(_)) = target_from_context else {
                log::warn!("[Trigger] `{primitive}` requires a trap member target; not binding");
                return None;
            };
            let Some(request) = crate::traps::commands::trap_request_for_step(primitive, args)
            else {
                log::warn!("[Trigger] `{primitive}` has invalid args; not binding");
                return None;
            };
            Some(BoundTriggerCommand::Trap { target, request })
        }
        primitive if postretro_foundation::is_attack_pool_primitive(primitive) => {
            let Some(target @ BoundTarget::Entity(_)) = target_from_context else {
                log::warn!(
                    "[Trigger] `{primitive}` requires an attack pool member target; not binding"
                );
                return None;
            };
            let verb = crate::attack_pools::AttackPoolVerb::from_primitive(primitive)
                .expect("an attack-pool primitive names a verb");
            Some(BoundTriggerCommand::AttackPool { target, verb })
        }
        "spawnFromSpawner" => match target_from_context {
            // A spawner member's `fire()` step: that spawner only.
            Some(target @ BoundTarget::Entity(_)) => Some(BoundTriggerCommand::Spawn { target }),
            // The raw tag-keyed descriptor stays valid wire data.
            Some(BoundTarget::Tag(tag)) if !tag.is_empty() => Some(BoundTriggerCommand::Spawn {
                target: BoundTarget::Tag(tag),
            }),
            Some(BoundTarget::Tag(_)) => {
                log::warn!(
                    "[Trigger] spawnFromSpawner requires a non-empty fire-time tag target; not binding"
                );
                None
            }
            _ => {
                log::warn!(
                    "[Trigger] spawnFromSpawner requires a spawner member or fire-time tag target; not binding"
                );
                None
            }
        },
        "fireItemSpawn" => match target_from_context {
            Some(target @ (BoundTarget::Entity(_) | BoundTarget::FiredItemSpawn)) => {
                Some(BoundTriggerCommand::ItemSpawnFire { target })
            }
            _ => {
                log::warn!(
                    "[Trigger] fireItemSpawn requires an item point member or `on.itemSpawn`; not binding"
                );
                None
            }
        },
        _ => None,
    }
}

fn bind_store_slot(
    args: &serde_json::Value,
    site: BindSite,
    slot_table: &SlotTable,
    script_ctx: Option<&ScriptCtx>,
) -> Option<BoundTriggerCommand> {
    let args: SetStateArgs = match serde_json::from_value(args.clone()) {
        Ok(args) => args,
        Err(error) => {
            log::warn!("[Trigger] setState has invalid args; not binding: {error}");
            return None;
        }
    };
    if slot_table
        .get(&args.slot)
        .is_some_and(|record| record.schema.per_owner)
    {
        log::warn!(
            "[Trigger] setState rejects per-owner slot `{}` at bind time",
            args.slot
        );
        return None;
    }
    if crate::scripting::reactions::system_commands::is_ir_node(&args.value) {
        let Some(script_ctx) = script_ctx else {
            log::warn!(
                "[Trigger] runtime setState for `{}` requires the install-time ScriptCtx; not binding",
                args.slot
            );
            return None;
        };
        let root = match ir_node_from_json(args.value.clone(), "setState.value") {
            Ok(root) => root,
            Err(error) => {
                log::warn!(
                    "[Trigger] setState runtime value for `{}` is invalid; not binding: {error}",
                    args.slot
                );
                return None;
            }
        };
        let baked = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some(args.slot.clone()),
            root,
        };
        let scope = match site {
            BindSite::Trigger => DispatchScope::script(script_ctx.clone(), TRIGGER_EVENT_INPUTS),
            BindSite::Teleport | BindSite::Seam | BindSite::ItemTaken => {
                DispatchScope::script(script_ctx.clone(), &[])
            }
            BindSite::PlayerEvent => {
                DispatchScope::player_event(script_ctx.clone(), TRIGGER_EVENT_INPUTS)
            }
        };
        let program = match bind(&baked, &scope) {
            Ok(program) => program,
            Err(error) => {
                log::warn!(
                    "[Trigger] setState runtime value for `{}` cannot bind; not binding: {error}",
                    args.slot
                );
                return None;
            }
        };
        return Some(BoundTriggerCommand::StoreSlot {
            slot: args.slot,
            value: BoundStoreValue::Ir(program),
        });
    }

    let Some(record) = slot_table.get(&args.slot) else {
        log::warn!(
            "[Trigger] setState references unknown slot `{}`; not binding",
            args.slot
        );
        return None;
    };
    if record.schema.readonly {
        log::warn!(
            "[Trigger] setState rejects readonly slot `{}` at bind time",
            args.slot
        );
        return None;
    }
    let value = match json_value_for_slot(&args.slot, &record.schema.slot_type, &args.value)
        .and_then(|value| validate_slot_value(&args.slot, &record.schema, value))
    {
        Ok(value) => value,
        Err(error) => {
            log::warn!(
                "[Trigger] setState for `{}` is invalid; not binding: {error}",
                args.slot
            );
            return None;
        }
    };
    Some(BoundTriggerCommand::StoreSlot {
        slot: args.slot,
        value: BoundStoreValue::Literal(value),
    })
}
