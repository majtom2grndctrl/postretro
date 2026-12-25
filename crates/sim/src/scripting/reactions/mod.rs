// Scripting reaction dispatch adapters and compatibility re-exports.
// See: context/lib/scripting.md §10
#![allow(unused_imports)]

use postretro_entities::{DataRegistry, ScriptCtx};
use postretro_foundation::IrValue;
use postretro_scripting_core::reaction_dispatch::{
    NamedEventDispatchContext, dispatch_deferred_named_events_with_sequences,
    fire_named_event_with_sequences,
};
use postretro_scripting_core::reaction_registry::{
    ReactionPrimitiveRegistry, SystemReactionRegistry,
};
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
use postretro_scripting_core::state_crossings::{CrossingDetector, CrossingFire};

pub(crate) use crate::fx::emitter_reactions::{set_emitter_rate, set_spin_rate};
pub(crate) use crate::fx::fog_reactions::{
    set_fog_animation, set_fog_density, set_fog_edge_softness, set_fog_falloff, set_fog_glow,
    set_fog_params,
};
pub(crate) use crate::health::reactions as apply_damage;
pub(crate) use animation as set_animation_state;

pub(crate) mod animation;
pub(crate) mod npc_equipment;
pub(crate) mod npc_state;
pub mod registry;
pub mod system_commands;

#[cfg(any(test, feature = "test-support"))]
pub mod log_capture;

pub(crate) use postretro_scripting_core::reaction_registry::ReactionError;

/// Detect settled state crossings and synchronously dispatch their named reactions.
/// App owns the surrounding frame and system-command drains; this owns their shared dispatch seam.
/// The slot table is borrowed only while detecting: a fired body writes the
/// store at dispatch.
pub fn dispatch_state_crossings_with_sequences(
    crossing_detector: &mut CrossingDetector,
    data_registry: &DataRegistry,
    sequence_registry: &SequencedPrimitiveRegistry,
    reaction_registry: &ReactionPrimitiveRegistry,
    system_registry: &SystemReactionRegistry,
    script_ctx: &ScriptCtx,
) -> Vec<String> {
    let crossing_events = crossing_detector.detect(&script_ctx.slot_table.borrow());
    dispatch_crossing_fires_with_sequences(
        crossing_events,
        data_registry,
        sequence_registry,
        reaction_registry,
        system_registry,
        script_ctx,
    )
}

/// Dispatch captured direction/source records against the frame's settled store.
/// Raw sample observation never runs reactions inside snapshot apply.
pub fn dispatch_crossing_fires_with_sequences(
    crossing_events: Vec<CrossingFire>,
    data_registry: &DataRegistry,
    sequence_registry: &SequencedPrimitiveRegistry,
    reaction_registry: &ReactionPrimitiveRegistry,
    system_registry: &SystemReactionRegistry,
    script_ctx: &ScriptCtx,
) -> Vec<String> {
    // Chained names from a `fire` step or a fired `Primitive`'s `on_complete`.
    // Previously discarded (`let _ =`); capturing them activates `on_complete`
    // chaining and `fire` steps for crossing-fired reactions.
    let mut chained = Vec::new();
    for fire in &crossing_events {
        let dispatch_values = [("@rising".to_string(), IrValue::Bool(fire.rising))];
        let source = data_registry.crossings.get(fire.source_id).map_or(
            postretro_entities::MachineSource::HostMirrored,
            |crossing| {
                postretro_scripting_core::state_crossings::crossing_machine_source(
                    crossing,
                    &script_ctx.slot_table.borrow(),
                )
            },
        );
        chained.extend(fire_named_event_with_sequences(
            &fire.reaction,
            data_registry,
            sequence_registry,
            reaction_registry,
            system_registry,
            script_ctx,
            Some(NamedEventDispatchContext {
                origin: postretro_entities::FireOrigin::EveryMachine(source),
                source: format!("crossing:{}", fire.source_id),
                values: &dispatch_values,
                // Crossings publish no emitter.
                emitter: None,
            }),
        ));
    }
    if !chained.is_empty() {
        dispatch_deferred_named_events_with_sequences(
            chained,
            data_registry,
            sequence_registry,
            reaction_registry,
            system_registry,
            script_ctx,
        );
    }
    crossing_events
        .into_iter()
        .map(|fire| fire.reaction)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_entities::{
        CrossingCondition, CrossingDescriptor, NamedReaction, NumericRange, PrimitiveDescriptor,
        ReactionDescriptor, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
    };
    use postretro_scripting_core::reaction_registry::SystemReactionCommand;

    use crate::scripting_systems::system_reactions::{
        SystemReactionIrBindings, SystemReactionIrDispatch, register_system_reaction_primitives,
    };

    fn number_slot(default: f32) -> SlotRecord {
        SlotRecord::new(SlotSchema {
            slot_type: SlotType::Number,
            default: Some(SlotValue::Number(default)),
            range: Some(NumericRange {
                min: 0.0,
                max: 10.0,
            }),
            persist: false,
            readonly: false,
            ownership: SlotOwnership::Mod,
            network: Default::default(),
            per_owner: false,
            accumulate: None,
        })
    }

    fn system_reaction(name: &str, primitive: &str, args: serde_json::Value) -> NamedReaction {
        NamedReaction {
            name: name.to_string(),
            unnamed: false,
            descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                primitive: primitive.to_string(),
                target: None,
                kind: None,
                tag: None,
                on_complete: None,
                args,
            }),
        }
    }

    fn drain_direction_write(
        ctx: &ScriptCtx,
        bindings: &SystemReactionIrBindings,
    ) -> (SystemReactionIrDispatch, usize, String) {
        let mut outcome = None;
        let mut unrelated_commands = 0;
        let mut source = None;
        for command in ctx.system_commands.take() {
            match command {
                SystemReactionCommand::SetState {
                    slot,
                    value,
                    dispatch_source,
                    dispatch_values,
                } => {
                    source = Some(dispatch_source.clone());
                    outcome = Some(bindings.dispatch(
                        &slot,
                        &value,
                        &dispatch_source,
                        &dispatch_values,
                        ctx,
                    ));
                }
                SystemReactionCommand::PlaySound { .. } => unrelated_commands += 1,
                other => panic!("unexpected command in crossing fixture: {other:?}"),
            }
        }
        (
            outcome.expect("direction reaction enqueues one setState"),
            unrelated_commands,
            source.expect("setState carries a firing-source identity"),
        )
    }

    #[test]
    fn both_edge_crossing_carries_direction_while_sourceless_dispatch_skips_it() {
        let ctx = ScriptCtx::new();
        ctx.slot_table
            .borrow_mut()
            .insert_namespace(
                "acceptance",
                vec![
                    ("source".to_string(), number_slot(0.0)),
                    ("direction".to_string(), number_slot(7.0)),
                ],
            )
            .unwrap();
        let direction_value = serde_json::json!({
            "op": "select",
            "cond": { "op": "input", "name": "@rising" },
            "a": { "op": "const", "value": 1 },
            "b": { "op": "const", "value": 0 }
        });
        let mut data = DataRegistry::new();
        data.populate_level(
            vec![
                system_reaction(
                    "levelLoad",
                    "setState",
                    serde_json::json!({
                        "slot": "acceptance.direction",
                        "value": direction_value
                    }),
                ),
                system_reaction(
                    "levelLoad",
                    "playSound",
                    serde_json::json!({ "sound": "unrelated" }),
                ),
            ],
            vec![CrossingDescriptor {
                slot: Some("acceptance.source".to_string()),
                condition: CrossingCondition::Above { threshold: 0.5 },
                max: 1.0,
                edge: Some("both".to_string()),
                fire: vec!["levelLoad".to_string()],
            }],
            &[],
        );

        let sequence_registry = SequencedPrimitiveRegistry::new();
        let reaction_registry = ReactionPrimitiveRegistry::new();
        let mut system_registry = SystemReactionRegistry::new();
        register_system_reaction_primitives(&mut system_registry);
        let mut bindings = SystemReactionIrBindings::default();
        bindings.rebuild(&data, &ctx);
        let mut detector = CrossingDetector::new();
        detector.initialize(&data, &ctx.slot_table.borrow(), &ctx);

        fire_named_event_with_sequences(
            "levelLoad",
            &data,
            &sequence_registry,
            &reaction_registry,
            &system_registry,
            &ctx,
            None,
        );
        assert_eq!(
            drain_direction_write(&ctx, &bindings),
            (
                SystemReactionIrDispatch::Rejected,
                1,
                "named:levelLoad".to_string(),
            ),
            "levelLoad publishes no @rising, but unrelated reactions still dispatch"
        );
        assert_eq!(
            ctx.slot_table
                .borrow()
                .get("acceptance.direction")
                .unwrap()
                .value,
            Some(SlotValue::Number(7.0))
        );

        for (source, expected_direction) in [(1.0, 1.0), (0.0, 0.0)] {
            ctx.slot_table
                .borrow_mut()
                .get_mut("acceptance.source")
                .unwrap()
                .value = Some(SlotValue::Number(source));
            assert_eq!(
                dispatch_state_crossings_with_sequences(
                    &mut detector,
                    &data,
                    &sequence_registry,
                    &reaction_registry,
                    &system_registry,
                    &ctx,
                ),
                vec!["levelLoad".to_string()]
            );
            assert_eq!(
                drain_direction_write(&ctx, &bindings),
                (
                    SystemReactionIrDispatch::Evaluated,
                    1,
                    "crossing:0".to_string(),
                )
            );
            assert_eq!(
                ctx.slot_table
                    .borrow()
                    .get("acceptance.direction")
                    .unwrap()
                    .value,
                Some(SlotValue::Number(expected_direction)),
                "select(on.rising, 1, 0) observes the crossing's value direction"
            );
        }
    }
}
