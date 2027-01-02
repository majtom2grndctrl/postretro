// Data-context descriptor VM bridges and runtime manifest types.
// See: context/lib/scripting.md §2 (Context Model) — data context lifecycle;
//      §10 (Reaction Primitives) — named-reaction and crossing vocabulary.
//
// Descriptor structs/enums stay in the floor crates; this crate owns only the
// per-runtime converters, runtime manifest values, validators, and VM adapters.

// Shared external imports, re-exported so submodules pick them up via
// `use super::*`. Keeping them here (rather than per file) avoids a tailored
// import list in every submodule and keeps the wiring in one place.
pub use mlua::{Table, Value as LuaValue};
pub use rquickjs::{Array, Ctx, Object, Value as JsValue};
pub use std::collections::{BTreeSet, HashMap};

#[allow(unused_imports)]
pub use super::components::mesh::{AnimationState, InterruptPolicy};
pub use super::data_registry::{ScopedCrossing, ScopedReaction};
pub use super::registry::EntityId;
pub use super::runtime::{
    Frontend, MenuCamera, ModAttenuation, ModAttenuationCurve, ModAudioProfile, ModBloomProfile,
    ModBloomResolution, ModGhostAudio, ModGhostTransparency, ModInputBinding, ModInputBlock,
    ModInputCommand, ModInputGlyphs, ModLoading, ModMapEntry, ModMoverDefaults, ModParticleProfile,
    ModReflectionProfile, ModReflectionStyle, ModRenderProfile, ModSpecularProfile,
    ModSpecularStyle, SavesManifest,
};
pub use crate::ir::IrType;
pub use crate::ui::descriptor::{
    AnchoredTree, AnnounceWidget, BarMax, BarMaxStateRef, BarWidget, BindSource, Border,
    BoundScalar, ButtonWidget, CaptureMode, CellInit, ColorValue, CompareOp, ContainerWidget,
    Disabled, FocusNeighbors, FocusPolicy, GridWidget, ImageWidget, LocalState, PanelBind,
    PanelTween, PanelWidget, Predicate, PredicateCompare, PredicateValue, Priority, RepeatPolicy,
    RingRadiusRange, RingWidget, Role, ScalarValue, SliderBind, SliderValueDisplay, SliderWidget,
    SpacerWidget, SpacingValue, TextBind, TextTween, TextWidget, UiExpression, ValueTextCase,
    Widget, unknown_compare_op_reason,
};
#[allow(unused_imports)]
pub use crate::ui::layout::Anchor;
pub use crate::ui::style_ranges::{Flash, Pulse, StyleEntry, StyleRanges};

/// Trigger-pool arrays contain at most this many slots. Holes within the
/// bounded range are valid; an oversized container degrades as one malformed
/// field so descriptor parsing stays bounded in both VMs.
const MAX_TRIGGER_POOL_CONTAINER_ENTRIES: usize = 4_096;
const MAX_IMPACT_EVENT_CONTAINER_ENTRIES: usize = 4_096;

fn nullish_primitive_args(primitive: &str) -> serde_json::Value {
    // Light animation uses null/nil to clear. Other primitives retain their
    // empty-object default so argument-free handlers still deserialize.
    if primitive == "setLightAnimation" {
        serde_json::Value::Null
    } else {
        serde_json::Value::Object(Default::default())
    }
}

// Sibling scripting modules referenced by the converters. Re-exported so the
// nested converter files reach them via `use super::super::*`.
pub use super::components::mesh::DEFAULT_CROSSFADE_MS;
pub use super::conv;

mod allegiance;
mod arms_block;
mod attack_budgets;
mod attack_mode_lowering;
mod attack_strike_lowering;
mod audio_profile;
mod behavior_lowering;
mod charge_block;
mod declaration_list;
mod dropped_wieldables;
mod effect_references;
mod equipment_lowering;
mod error;
mod fluids;
mod fonts;
mod ghost_flag;
mod ghost_styles;
mod glow_block;
mod hit_declarations;
mod impact_block;
mod input_block;
mod inventory_block;
mod item_spawns;
mod life_states;
mod loading_manifest;
mod movement_sounds;
pub(crate) mod npc_manifest;
mod particles;
mod player_events;
mod player_requests;
mod presentation_overlays;
mod press_target;
mod reaction_args;
mod resources;
mod runtime_manifest;
mod saves_manifest;
mod shared_movement_block;
mod strict_block;
mod strike_block;
mod surfaces;
mod swim_block;
mod text_shadows;
mod transactions;
mod trigger_events;
mod validate;
mod vault_block;
mod view_pose_block;
mod viewmodel_motion_block;
mod vm_adapters;
mod weapon_clips_block;
mod weapon_speed;

mod js {
    mod arms;
    pub mod audio_profile;
    mod behavior;
    pub mod entity;
    mod equipment;
    mod glow;
    pub mod input_block;
    pub mod loading_manifest;
    pub mod manifest;
    mod mesh_mounts;
    pub mod movement;
    pub mod movement_view_feel;
    pub mod reactions;
    pub mod readers;
    pub mod saves_manifest;
    mod strict_block;
    pub mod trigger_events;
    pub mod ui_binds;
    pub mod ui_widgets;
    mod weapon;
    mod weapon_speed;
}

mod lua {
    mod arms;
    pub mod audio_profile;
    mod behavior;
    pub mod entity;
    mod equipment;
    mod glow;
    pub mod input_block;
    pub mod loading_manifest;
    pub mod manifest;
    pub mod maps;
    mod mesh_mounts;
    pub mod movement;
    pub mod movement_view_feel;
    pub mod reactions;
    pub mod saves_manifest;
    mod strict_block;
    pub mod trigger_events;
    pub mod ui_binds;
    pub mod ui_widgets;
    mod weapon;
    mod weapon_speed;
}

// Re-export every submodule item so external references to
// `data_descriptors::Item` keep resolving and submodules can reach each other
// (top-level files via `use super::*`, nested files via `use super::super::*`).
pub use allegiance::{
    drain_friendly_fire_js, drain_friendly_fire_lua, friendly_fire_row_from_json,
    player_descriptor_faction_error,
};
pub(crate) use arms_block::*;
pub use attack_budgets::{drain_attack_budgets_js, drain_attack_budgets_lua};
pub(crate) use attack_mode_lowering::{lower_attack_weapon_and_mode, lower_weapon_attack_modes};
pub(crate) use attack_strike_lowering::{
    check_attack_strike, lower_attack_strike, refuse_strike_fields,
};
pub(crate) use audio_profile::*;
#[cfg(test)]
pub(crate) use behavior_lowering::lowering_runs;
pub(crate) use behavior_lowering::{
    lower_behavior, staggered_type_error, stance_floor_warning_scope,
};
pub(crate) use charge_block::*;
pub use dropped_wieldables::{drain_dropped_wieldables_js, drain_dropped_wieldables_lua};
pub(crate) use effect_references::{emitter_component_from_json, lower_projectile_trails};
pub(crate) use equipment_lowering::equipment_entries_from_json;
pub use error::*;
pub use fluids::{drain_fluids_js, drain_fluids_lua};
pub(crate) use fonts::*;
pub use fonts::{drain_fonts_js, drain_fonts_lua};
pub(crate) use ghost_flag::*;
pub use ghost_styles::{drain_ghost_styles_js, drain_ghost_styles_lua};
pub(crate) use glow_block::*;
pub(crate) use hit_declarations::HitDeclarations;
pub use impact_block::{drain_impact_defaults_js, drain_impact_defaults_lua};
pub(crate) use impact_block::{health_descriptor_from_json, take_weapon_impact};
pub(crate) use inventory_block::{inventory_from_json, lower_quick_melee};
pub use item_spawns::{drain_item_spawns_js, drain_item_spawns_lua};
pub(crate) use life_states::*;
pub(crate) use movement_sounds::*;
pub use particles::{drain_particles_js, drain_particles_lua};
pub use player_events::{PlayerEventSite, drain_player_events_js, drain_player_events_lua};
pub use player_requests::{drain_player_requests_js, drain_player_requests_lua};
pub use presentation_overlays::{drain_presentation_overlays_js, drain_presentation_overlays_lua};
pub use press_target::{press_target_from_js, press_target_from_lua, validate_press_args};
pub use resources::{drain_resources_js, drain_resources_lua};
pub use runtime_manifest::*;
pub(crate) use shared_movement_block::*;
pub(crate) use strict_block::{MAX_INHERITANCE_WALK, RawBlock, RawValue};
pub(crate) use strike_block::*;
pub use surfaces::{drain_surfaces_js, drain_surfaces_lua};
pub(crate) use swim_block::*;
pub(crate) use text_shadows::*;
pub use transactions::{drain_transactions_js, drain_transactions_lua};
pub use validate::*;
pub(crate) use vault_block::*;
pub(crate) use view_pose_block::*;
pub(crate) use viewmodel_motion_block::*;
pub use vm_adapters::*;
pub(crate) use weapon_clips_block::*;
pub(crate) use weapon_speed::*;

pub use postretro_entities::data_descriptors::{
    ComposedPlayerEvent, CrossingCondition, CrossingDescriptor, EntityTypeDescriptor, GroupKind,
    GroupTarget, InventoryDescriptor, ItemEventDescriptor, LifeStatesDescriptor,
    LocomotionDescriptor, MeshDescriptor, NamedReaction, PlayerEventDescriptor, PlayerEventEdge,
    PlayerEventSource, PlayerEventTrigger, PrimitiveDescriptor, ProgressDescriptor,
    RawAnimationState, RawMeshDescriptor, ReactionDescriptor, SeamEvent, SeamEventDescriptor,
    SequenceStep, SequenceTarget, TeleportEventDescriptor, TriggerEventDescriptor, TriggerPoolArm,
    TriggerPoolDescriptor, VolumeTriggerEventDescriptor, build_crossing, build_predicate_crossing,
};
pub use postretro_foundation::data_descriptors::LightDescriptor;
pub use postretro_foundation::data_descriptors::types::{
    arms::*, behavior::*, combat::*, fluid::*, font::*, ghost_style::*, glow::*, impact::*,
    knockback::*, manifest::*, movement::*, particles::*, shared_movement::*, slopes::*,
    surface::*, text_shadow::*, touchable::*, viewmodel_motion::*, weapon_clips::*,
};

pub use js::audio_profile::*;
pub use js::entity::*;
pub use js::input_block::*;
pub use js::loading_manifest::*;
pub use js::manifest::*;
pub use js::movement::*;
pub use js::movement_view_feel::*;
pub use js::reactions::*;
pub use js::readers::*;
pub use js::saves_manifest::*;
pub use js::trigger_events::*;
pub use js::ui_binds::*;
pub use js::ui_widgets::*;

pub use lua::audio_profile::*;
pub use lua::entity::*;
pub use lua::input_block::*;
pub use lua::loading_manifest::*;
pub use lua::manifest::*;
pub use lua::maps::*;
pub use lua::movement::*;
pub use lua::movement_view_feel::*;
pub use lua::reactions::*;
pub use lua::saves_manifest::*;
pub use lua::trigger_events::*;
pub use lua::ui_binds::*;
pub use lua::ui_widgets::*;

#[cfg(test)]
mod tests;
