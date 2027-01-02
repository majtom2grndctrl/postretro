// VM-coupled scripting substrate: runtime hosts, FFI conversion, registries, and SDK types.
// See: context/lib/scripting.md §12

#![deny(unsafe_code)]
#![allow(dead_code)]

pub mod components {
    pub use postretro_entities::components::*;
}

pub mod ctx {
    pub use postretro_entities::ctx::*;
}

pub mod data_registry {
    pub use postretro_entities::data_registry::*;
}

pub mod engine_state_catalog {
    pub use postretro_entities::engine_state_catalog::*;
}

pub mod error {
    pub use postretro_entities::scripting::error::*;
}

pub mod foundation_pods {
    pub use postretro_foundation::foundation_pods::*;
}

pub mod ir {
    pub use postretro_foundation::ir::*;

    #[cfg(test)]
    mod e2e_tests;
    #[cfg(test)]
    mod parity_tests;
    #[cfg(test)]
    pub mod test_scope;
    #[cfg(test)]
    mod ui_predicate_parity_tests;
}

pub mod attack_budget_vocabulary;
#[cfg(test)]
mod defense_read_tests;
pub mod defense_vocabulary;
#[cfg(test)]
mod inside_read_tests;
pub mod resource_vocabulary;

#[path = "ir/scopes.rs"]
pub mod ir_scopes;

#[path = "ir/attack_mode_inputs.rs"]
mod attack_mode_inputs;
#[path = "ir/life_state_inputs.rs"]
mod life_state_inputs;

#[path = "ir/player_scope.rs"]
pub mod ir_player_scope;

#[path = "ir/player_value_validation.rs"]
mod ir_player_value_validation;

#[path = "ir/pair_scope.rs"]
pub mod ir_pair_scope;

#[path = "ir/pair_validation.rs"]
pub mod ir_pair_validation;

#[path = "ir/layer_validation.rs"]
pub mod ir_layer_validation;

pub mod provenance {
    pub use postretro_entities::provenance::*;
}

pub mod registry {
    pub use postretro_entities::registry::*;
}

pub mod slot_table {
    pub use postretro_entities::slot_table::*;
}

pub mod value_types {
    pub use postretro_foundation::value_types::*;
}

pub mod ui;

pub mod conv;
pub mod data_descriptors;
pub mod game_state_refs;
pub mod group_resolution;
pub mod late_steps;
pub mod level_data_context;
mod life_state_remap;
pub mod luau;
pub mod luau_prelude;
pub mod luau_require;
pub mod luau_virtual_modules;
pub mod occupancy_references;
pub mod player_event_scope;
pub mod player_slots;
pub mod primitive_adapters;
pub mod primitives_registry;
pub mod quickjs;
pub mod reaction_dispatch;
pub mod reaction_registry;
pub mod refresh_plan;
pub mod runtime;
pub mod sequence;
#[cfg(debug_assertions)]
pub mod sky_module;
pub mod staged_manifest;
pub mod state_crossings;
pub mod store_bridge;
pub mod store_identity;
pub mod typedef;

pub use store_identity::{StoreIdentityLedger, generate_durable_key};

#[cfg(debug_assertions)]
pub mod watcher;
// Only the watcher uses the debouncer, and a manifest cannot gate a dependency
// on `debug_assertions`.
#[cfg(not(debug_assertions))]
use notify_debouncer_full as _;
#[cfg(not(debug_assertions))]
use postretro_sky as _;
