//! Host reaction steps capture NPC subjects now and apply named equipment next tick.
//! See: context/lib/scripting.md §12 (Equipment steps).

use postretro_entities::{EntityId, EntityRegistry, NpcEquipmentRequest, NpcEquipmentRequestKind};
use postretro_scripting_core::group_resolution::is_player_pawn;
use postretro_scripting_core::reaction_registry::{ReactionError, ReactionPrimitiveRegistry};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EquipArgs {
    set: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WieldArgs {
    weapon: String,
}

pub(crate) fn parse_request(
    primitive: &str,
    args: &serde_json::Value,
) -> Result<NpcEquipmentRequestKind, ReactionError> {
    let invalid = |error| ReactionError::InvalidArgument {
        reason: format!("{primitive}: invalid args: {error}"),
    };
    match primitive {
        "equipNpc" => serde_json::from_value::<EquipArgs>(args.clone())
            .map(|args| NpcEquipmentRequestKind::Equip { set: args.set })
            .map_err(invalid),
        "wieldNpc" => serde_json::from_value::<WieldArgs>(args.clone())
            .map(|args| NpcEquipmentRequestKind::Wield {
                weapon: args.weapon,
            })
            .map_err(invalid),
        _ => unreachable!("only equipment primitives reach their parser"),
    }
}

pub(crate) fn queue_request(
    registry: &mut EntityRegistry,
    targets: &[EntityId],
    kind: NpcEquipmentRequestKind,
) {
    let subjects: Vec<_> = targets
        .iter()
        .copied()
        .filter(|&id| registry.is_npc(id) && !is_player_pawn(registry, id))
        .collect();
    if subjects.is_empty() {
        return;
    }
    registry.queue_npc_equipment_request(NpcEquipmentRequest { subjects, kind });
}

pub(crate) fn register_npc_equipment_reactions(registry: &mut ReactionPrimitiveRegistry) {
    for primitive in ["equipNpc", "wieldNpc"] {
        registry.register(primitive, move |registry, targets, args| {
            queue_request(registry, targets, parse_request(primitive, args)?);
            Ok(())
        });
    }
}
