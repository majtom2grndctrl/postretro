//! Validated NPC command binding.
//! See: context/lib/scripting.md §12.

use crate::scripting::reactions::npc_state::UpdateNpcStateArgs;
use crate::trigger_commands::{BoundTarget, BoundTriggerCommand};

pub(super) fn bind_npc_state(
    target_from_context: Option<BoundTarget>,
    args: &serde_json::Value,
) -> Option<BoundTriggerCommand> {
    let Some(target) = target_from_context else {
        log::warn!("[Trigger] updateNpcState requires a tag or group target; not binding");
        return None;
    };
    let args: UpdateNpcStateArgs = match serde_json::from_value(args.clone()) {
        Ok(args) => args,
        Err(error) => {
            log::warn!("[Trigger] updateNpcState has invalid args; not binding: {error}");
            return None;
        }
    };
    Some(BoundTriggerCommand::UpdateNpcState {
        target,
        aggro: args.aggro,
    })
}

pub(super) fn bind_npc_equipment(
    primitive: &str,
    target: Option<BoundTarget>,
    args: &serde_json::Value,
) -> Option<BoundTriggerCommand> {
    let Some(target @ (BoundTarget::Tag(_) | BoundTarget::Group(_))) = target else {
        log::warn!("[Trigger] {primitive} requires a tag or group target; not binding");
        return None;
    };
    match crate::scripting::reactions::npc_equipment::parse_request(primitive, args) {
        Ok(request) => Some(BoundTriggerCommand::NpcEquipment { target, request }),
        Err(error) => {
            log::warn!("[Trigger] {primitive} not binding: {error}");
            None
        }
    }
}
