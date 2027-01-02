// Top-level scripting runtime: owns both subsystems and dispatches by file
// extension. See: context/lib/scripting.md

mod ask_checks;
mod attack_availability;
mod compile;
mod core;
mod data_script;
mod engine_weapons;
mod entity_checks;
mod equipment_checks;
mod give_checks;
mod input_block;
mod level_vm;
mod loading_screen;
mod mod_init;
mod mod_init_exec;
mod npc_reload_speed;
mod saves_manifest;
mod staged_commit;
#[cfg(debug_assertions)]
mod staged_preflight;
mod strike_attacks;
mod transaction_checks;
mod types;
#[cfg(debug_assertions)]
mod visual_deferral;

pub(crate) use engine_weapons::register_engine_weapons;
pub(crate) use entity_checks::{
    check_entity_defense_references, check_manifest_resource_references,
};
pub use input_block::{ModInputBinding, ModInputBlock, ModInputCommand, ModInputGlyphs};
pub use level_vm::LevelScriptVm;
pub use loading_screen::ModLoading;
pub use saves_manifest::{
    MAX_CHARACTER_SLOTS, MAX_RUN_SLOTS, OnQuit, SaveSlotCounts, SavesManifest,
};
pub(crate) use transaction_checks::IncomingTransactions;
pub use types::{
    Frontend, MenuCamera, ModAttenuation, ModAttenuationCurve, ModAudioProfile, ModBloomProfile,
    ModBloomResolution, ModGhostAudio, ModGhostTransparency, ModManifestResult, ModMapEntry,
    ModMoverDefaults, ModParticleProfile, ModReflectionProfile, ModReflectionStyle,
    ModRenderProfile, ModSpecularProfile, ModSpecularStyle, PressFaultPolicy, ReloadSummary,
    ScriptRuntime, ScriptRuntimeConfig, StagedManifestCommitOutcome,
};
pub(crate) use types::{
    check_fluid_status_references, validate_mod_manifest_id, validate_mod_manifest_version,
};

#[cfg(all(test, debug_assertions))]
#[path = "assist_validation_tests.rs"]
mod assist_validation_tests;
#[cfg(all(test, debug_assertions))]
#[path = "charge_clips_load_tests.rs"]
mod charge_clips_load_tests;
#[cfg(all(test, debug_assertions))]
#[path = "dropped_weapons_surface_tests.rs"]
mod dropped_weapons_surface_tests;
#[cfg(all(test, debug_assertions))]
#[path = "gives_surface_tests.rs"]
mod gives_surface_tests;
#[cfg(all(test, debug_assertions))]
mod item_and_resource_load_validation_tests;
#[cfg(all(test, debug_assertions))]
#[path = "item_points_surface_tests.rs"]
mod item_points_surface_tests;
#[cfg(all(test, debug_assertions))]
#[path = "melee_docs_tests.rs"]
mod melee_docs_tests;
#[cfg(all(test, debug_assertions))]
#[path = "melee_load_tests.rs"]
mod melee_load_tests;
#[cfg(all(test, debug_assertions))]
#[path = "melee_surface_tests.rs"]
mod melee_surface_tests;
#[cfg(all(test, debug_assertions))]
#[path = "mod_root_test_fixtures.rs"]
mod mod_root_test_fixtures;
#[cfg(all(test, debug_assertions))]
#[path = "quick_melee_load_tests.rs"]
mod quick_melee_load_tests;
#[cfg(all(test, debug_assertions))]
#[path = "strike_attack_load_tests.rs"]
mod strike_attack_load_tests;
#[cfg(all(test, debug_assertions))]
#[path = "strike_field_load_tests.rs"]
mod strike_field_load_tests;
#[cfg(all(test, debug_assertions))]
#[path = "transactions_surface_tests.rs"]
mod transactions_surface_tests;
#[cfg(all(test, debug_assertions))]
#[path = "ui_expression_validation_tests.rs"]
mod ui_expression_validation_tests;
#[cfg(all(test, debug_assertions))]
#[path = "weapon_speed_load_tests.rs"]
mod weapon_speed_load_tests;
