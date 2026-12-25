//! Engine-owned declarative trigger state. Spatial AABBs live in TriggerVolumeBridge.

use super::kinematic_mover::MoverCommand;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerActivation {
    Touch,
    Use,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerFireMode {
    Once,
    Multiple,
}

/// The closed command a trigger's `command` KVP applies on Enter to every
/// brainless member carrying its `target_tag` whose kind accepts it. The
/// acceptance table lives in `postretro_sim::trigger_direct_commands`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerCommand {
    Start,
    Stop,
    Reverse,
    GoToPathNode(String),
    Fire,
}

/// Which carriers of its `target_tag` a trigger's command reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerTargetScope {
    #[default]
    Map,
    /// Those inside the trigger's own map group, at any depth.
    Group,
}

impl TriggerCommand {
    /// This command as a mover command, when it has one.
    pub fn mover_command(&self) -> Option<MoverCommand> {
        match self {
            Self::Start => Some(MoverCommand::Start),
            Self::Stop => Some(MoverCommand::Stop),
            Self::Reverse => Some(MoverCommand::Reverse),
            Self::GoToPathNode(node) => Some(MoverCommand::GoToPathNode(node.clone())),
            Self::Fire => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerVolumeComponent {
    pub activation: TriggerActivation,
    pub target_tag: String,
    #[serde(default)]
    pub target_scope: TriggerTargetScope,
    #[serde(default)]
    pub on_fire: String,
    #[serde(default)]
    pub on_exit: String,
    pub command: TriggerCommand,
    pub fire_mode: TriggerFireMode,
    pub rearm_ms: f32,
    pub enabled_on_spawn: bool,
    pub armed: bool,
    pub latched: bool,
    pub rearm_remaining_ms: f32,
    #[serde(default)]
    pub touch_reactivation_pending: bool,
}

impl TriggerVolumeComponent {
    /// A trigger whose `target_tag` reaches the whole map.
    // The authored trigger contract has eight independent fields; grouping them
    // would make call sites less legible without reducing state surface.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        activation: TriggerActivation,
        target_tag: String,
        on_fire: String,
        on_exit: String,
        command: TriggerCommand,
        fire_mode: TriggerFireMode,
        rearm_ms: f32,
        enabled_on_spawn: bool,
    ) -> Self {
        Self {
            activation,
            target_tag,
            target_scope: TriggerTargetScope::Map,
            on_fire,
            on_exit,
            command,
            fire_mode,
            rearm_ms,
            enabled_on_spawn,
            armed: enabled_on_spawn,
            latched: false,
            rearm_remaining_ms: 0.0,
            touch_reactivation_pending: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{Component, ComponentKind, ComponentValue};
    #[test]
    fn mutable_state_serde_round_trips() {
        let mut trigger = TriggerVolumeComponent::new(
            TriggerActivation::Use,
            "door".into(),
            "open_door".into(),
            "close_door".into(),
            TriggerCommand::Reverse,
            TriggerFireMode::Multiple,
            150.0,
            true,
        );
        trigger.armed = false;
        trigger.latched = true;
        trigger.rearm_remaining_ms = 42.0;
        let value = trigger.into_value();
        assert_eq!(value.kind(), ComponentKind::TriggerVolume);
        assert_eq!(
            serde_json::from_value::<ComponentValue>(serde_json::to_value(&value).unwrap())
                .unwrap(),
            value
        );
    }

    #[test]
    fn event_names_default_when_deserializing_pre_event_components() {
        let trigger = TriggerVolumeComponent::new(
            TriggerActivation::Touch,
            "lift".into(),
            "open_lift".into(),
            "close_lift".into(),
            TriggerCommand::Start,
            TriggerFireMode::Once,
            0.0,
            true,
        );
        let mut serialized = serde_json::to_value(trigger).unwrap();
        let fields = serialized.as_object_mut().unwrap();
        fields.remove("on_fire");
        fields.remove("on_exit");
        fields.remove("touch_reactivation_pending");

        let deserialized: TriggerVolumeComponent = serde_json::from_value(serialized).unwrap();
        assert_eq!(deserialized.on_fire, "");
        assert_eq!(deserialized.on_exit, "");
        assert!(!deserialized.touch_reactivation_pending);
    }
}
