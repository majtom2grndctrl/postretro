//! Owned data transferred from the staged mod-init worker to the main thread.

use std::collections::BTreeMap;
use std::path::PathBuf;

use postretro_foundation::{DroppedWieldables, ItemSpawns};

use super::super::data_descriptors::{
    EntityTypeDescriptor, FluidRegistry, GhostStyleRegistry, ImpactDefaults, ImpactEventDescriptor,
    ModThemeTokens, ParticleEffectRegistry, PresentationOverlay, PresentationTemplate,
    RegisteredUiTree, SurfaceRegistry, SwitchingDescriptor, TriggerPoolDescriptor,
    ViewmodelMotionDescriptor, WeaponPlacementDescriptor,
};
use super::super::data_registry::{
    FactionRegistry, FactionSentimentDescriptor, ScopedCrossing, ScopedReaction,
};
use super::super::runtime::{
    Frontend, ModAudioProfile, ModInputBlock, ModLoading, ModMapEntry, ModMoverDefaults,
    ModRenderProfile, SavesManifest,
};
use super::super::slot_table::StoreDeclarationSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StagedManifestDiagnosticSeverity {
    Info,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StagedManifestDiagnostic {
    pub severity: StagedManifestDiagnosticSeverity,
    pub message: String,
}

impl StagedManifestDiagnostic {
    pub(crate) fn info(message: impl Into<String>) -> Self {
        Self {
            severity: StagedManifestDiagnosticSeverity::Info,
            message: message.into(),
        }
    }

    pub(crate) fn error(message: impl Into<String>) -> Self {
        Self {
            severity: StagedManifestDiagnosticSeverity::Error,
            message: message.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StagedManifest {
    pub name: String,
    pub id: String,
    pub version: String,
    pub render: ModRenderProfile,
    pub movers: ModMoverDefaults,
    pub audio: ModAudioProfile,
    /// The author's optional `input` block; `None` when the manifest has none.
    pub input: Option<ModInputBlock>,
    pub switching: SwitchingDescriptor,
    pub default_npc_life_states: Option<postretro_entities::LifeStatesDescriptor>,
    pub corpse_budget: Option<u32>,
    pub default_weapon_placement: Option<WeaponPlacementDescriptor>,
    /// What becomes of weapons players drop.
    pub dropped_wieldables: DroppedWieldables,
    /// How item points hand their items out, where a point's own key is blank.
    pub item_spawns: ItemSpawns,
    pub default_viewmodel_motion: Option<ViewmodelMotionDescriptor>,
    pub entities: Vec<EntityTypeDescriptor>,
    pub factions: FactionRegistry,
    /// Original authored entries whose values are already resolved in
    /// `factions`; retained across the worker boundary to keep staged and
    /// ordinary manifest carriers equivalent.
    pub sentiment: Vec<FactionSentimentDescriptor>,
    /// Normalized top-level sentiment decay default, retained alongside the
    /// resolved faction registry across the staged worker boundary.
    pub faction_sentiment_decay: f32,
    pub entity_faction_names: Vec<Option<String>>,
    /// Committed whole; the app re-resolves the installed level's fluid
    /// volumes when the names change.
    pub fluids: FluidRegistry,
    /// Committed whole; the app re-resolves the installed level's ghost
    /// links against it.
    pub ghost_styles: GhostStyleRegistry,
    /// Committed whole, as are `surfaces` and `impact_defaults`: the next throw
    /// uses the edit, and one in flight keeps the layers it was thrown with.
    pub particles: ParticleEffectRegistry,
    pub surfaces: SurfaceRegistry,
    pub impact_defaults: ImpactDefaults,
    pub maps: Vec<ModMapEntry>,
    pub reactions: Vec<ScopedReaction>,
    pub crossings: Vec<ScopedCrossing>,
    pub events: Vec<ImpactEventDescriptor>,
    pub trigger_events: Vec<super::super::data_descriptors::TriggerEventDescriptor>,
    pub trigger_pools: Vec<TriggerPoolDescriptor>,
    pub npc_events: Vec<postretro_entities::NpcEventDescriptor>,
    pub player_events: Vec<super::super::data_descriptors::PlayerEventDescriptor>,
    pub ui_trees: Vec<RegisteredUiTree>,
    pub presentation_templates: Vec<PresentationTemplate>,
    pub presentation_overlays: Vec<PresentationOverlay>,
    pub theme: ModThemeTokens,
    pub frontend: Option<Frontend>,
    /// Mod UI images (key → mod-relative PNG path). The app reloads them only
    /// when this generation commits, like glyph art.
    pub ui_images: BTreeMap<String, String>,
    /// Mod-wide loading-screen pool. Commits with this generation, like
    /// `frontend`; a failed or stale build leaves the committed pool alone.
    pub loading: ModLoading,
    /// Declared save-slot counts; `None` when the manifest has no `saves`
    /// block. Carried with the staged manifest; the app reads it from the
    /// committed manifest at boot, not on a staged reload.
    pub saves: Option<SavesManifest>,
    pub store_declarations: StoreDeclarationSet,
    /// The registered damage vocabulary; see `ModManifestResult::defense`.
    pub defense: postretro_foundation::defense::DefenseVocabulary,
    /// The registered attack tokens and profiles; see
    /// `ModManifestResult::attack_budgets`.
    pub attack_budgets: postretro_foundation::attack_budget::AttackBudgetVocabulary,
    /// The registered carried resources; see `ModManifestResult::resources`.
    pub resources: postretro_foundation::resources::ResourceVocabulary,
    /// What the mod sells; see `ModManifestResult::transactions`.
    pub transactions: postretro_foundation::transactions::TransactionVocabulary,
    /// What its menus may ask for; see `ModManifestResult::player_requests`.
    pub player_requests: postretro_foundation::player_requests::PlayerRequestVocabulary,
    /// Canonical mod-init source dependencies carried across the worker→main
    /// thread boundary. The descriptor registry write and watcher classifier
    /// update both happen on the main thread in `commit_staged_manifest_result`,
    /// where the engine registry is mutably owned; this field is what makes the
    /// dependency set available at that commit point.
    pub dependency_paths: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum StagedManifestBuildStatus {
    Built(Box<StagedManifest>),
    NoStartScript,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StagedManifestBuildResult {
    pub generation: u64,
    pub mod_root: PathBuf,
    pub status: StagedManifestBuildStatus,
    pub diagnostics: Vec<StagedManifestDiagnostic>,
}
