//! VM-free entity registry and data substrate for Postretro.
//! See: context/lib/scripting.md §12.

#![deny(unsafe_code)]

pub mod asks;
mod attack_mode_numbers;
pub mod components;
pub mod ctx;
pub mod data_descriptors;
pub mod data_registry;
pub mod engine_state_catalog;
pub mod engine_state_collections;
pub mod held_commands;
mod life_state_table;
mod player_key;
pub mod presentation_binding;
pub mod presentation_correction;
pub mod presentation_overrides;
pub mod provenance;
pub mod reactions;
pub mod registry;
pub mod sales;
pub mod scripting;
pub mod slot_table;
pub mod taker;

#[cfg(feature = "script-ffi")]
mod ffi;

pub use components::ammo_reserve::AmmoReserve;
pub use components::deferred_effect::{
    DeferredEffectComponent, DeferredEffectKind, MAX_PENDING_EFFECTS_PER_ENTITY, PendingEffect,
};
pub use components::emissive_volume::{EmissiveAnimation, EmissiveVolumeComponent};
pub use components::entity_state::EntityStateComponent;
pub use components::ghost_link::GhostLinkComponent;
pub use components::kinematic_mover::{
    BlockPolicy, KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode, MoverCommand,
};
pub use components::seam::{SeamComponent, SeamReactions};
pub use components::teleporter::TeleporterComponent;
pub use components::trigger_volume::{
    TriggerActivation, TriggerCommand, TriggerFireMode, TriggerTargetScope, TriggerVolumeComponent,
};
pub use ctx::{ScriptCtx, WeakScriptCtx};
pub use data_descriptors::*;
pub use data_registry::{
    CROSS_FACTION_DEFAULT_SENTIMENT, DEFAULT_ENEMY_FACTION_INDEX, DEFAULT_ENEMY_FACTION_NAME,
    DataRegistry, FactionCompatibilitySnapshot, FactionDescriptor, FactionRegistry,
    FactionRelationship, FactionSentimentDescriptor, FactionSentimentMutationError,
    FactionSentimentState, FriendlyFireCompatibility, FriendlyFireDefaultsDescriptor,
    FriendlyFireDescriptor, FriendlyFireDispatch, FriendlyFireMutationError, FriendlyFireRow,
    FriendlyFireRowDescriptor, FriendlyFireShots, FriendlyFireState, FriendlyFireVerdict,
    LiveFactionSentiment, LiveFriendlyFire, MAX_FACTION_SENTIMENT_INDEX,
    MAX_FACTION_SENTIMENT_OVERRIDES, MAX_FRIENDLY_FIRE_DISPATCH_TYPES,
    MAX_FRIENDLY_FIRE_FACTION_INDEX, MAX_FRIENDLY_FIRE_OVERRIDES, PLAYER_FACTION_INDEX,
    PLAYER_FACTION_NAME, SAME_FACTION_DEFAULT_SENTIMENT, ScopedCrossing, ScopedReaction,
};
pub use engine_state_catalog::*;
pub use held_commands::{CommandTarget, HeldCommand, HeldCommands};
pub use player_key::PlayerKey;
pub use postretro_foundation::{
    MAX_PENDING_PRESENTATION_SPAWNS, PoseInputs, PresentationEasing, PresentationFact,
    PresentationFacts, PresentationFade, PresentationMotion, PresentationPresenter,
    PresentationSpawn, PresentationTemplateHandle,
};
pub use provenance::*;
pub use reactions::emitter::{
    AiCue, AiEmission, ContactHit, EMITTER_AT_TOKEN, Emitter, EventMoment, ImpactContact,
    MovementEmission, ThrowSite, WeaponEmission, freeze_contacts, shot_direction,
};
pub use reactions::machine_local::{
    ClientLanding, LandingScope, MachineRole, primitive_is_machine_local,
    system_reaction_is_machine_local,
};
pub use reactions::system_commands::{
    Audience, FireOrigin, FireSubject, MachineSource, Recipients, SystemCommandFireContext,
    SystemCommandQueue, SystemReactionCommand, TextEditCommand,
};
pub use registry::{
    Component, ComponentKind, ComponentValue, EntityId, EntityRegistry, FogVolumeComponent,
    NpcCarriedEquipment, NpcEquipmentItems, NpcEquipmentRequest, NpcEquipmentRequestKind,
    NpcEquipmentSpawn, NpcEquipmentSwitch, NpcEquipmentSwitchPhase, NpcWeaponOperation,
    NpcWieldPace, NpcWieldSource, RegistryError, ReservedSlot, Transform,
};
pub use sales::{SaleAttempt, SaleOf, Sales, SettlementWarnings};
pub use scripting::error::ScriptError;
pub use slot_table::*;
pub use taker::Taker;

pub mod respawn;
pub use respawn::{RespawnPlacement, RespawnPlacements, RespawnRequest};
