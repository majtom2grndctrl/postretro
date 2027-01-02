// Top-level scripting runtime types: the `ScriptRuntime` handle, its config and
// result types, and the hot-reload dependency classifier.
// See: context/lib/scripting.md

use std::collections::{BTreeMap, BTreeSet};
#[cfg(debug_assertions)]
use std::ffi::OsString;
#[cfg(debug_assertions)]
use std::path::Path;
#[cfg(debug_assertions)]
use std::path::PathBuf;

use super::input_block::ModInputBlock;
use super::loading_screen::ModLoading;
use super::saves_manifest::SavesManifest;
use crate::ctx::ScriptCtx;
use postretro_foundation::{DroppedWieldables, ItemSpawns};

use crate::data_descriptors::{
    EntityTypeDescriptor, FluidRegistry, GhostStyleRegistry, ImpactDefaults, ImpactEventDescriptor,
    ModFontAssets, ModThemeTokens, ParticleEffectRegistry, PlayerEventDescriptor,
    PresentationOverlay, PresentationTemplate, RegisteredUiTree, SurfaceRegistry,
    SwitchingDescriptor, TriggerEventDescriptor, TriggerPoolDescriptor, ViewmodelMotionDescriptor,
    WeaponPlacementDescriptor,
};
use crate::data_registry::{
    FactionRegistry, FactionSentimentDescriptor, ScopedCrossing, ScopedReaction,
};
pub use crate::foundation_pods::ModMapEntry;
use crate::luau::{LuauConfig, LuauSubsystem, Which as LuauWhich};
use crate::quickjs::{QuickJsConfig, QuickJsSubsystem};
use crate::registry::EntityId;
use crate::slot_table::StoreDeclarationSet;
#[cfg(debug_assertions)]
use crate::staged_manifest::StagedManifestBuildLane;

#[derive(Clone, Debug, PartialEq)]
pub struct MenuCamera {
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frontend {
    pub menu_tree: String,
    pub background_level: Option<String>,
    pub camera: MenuCamera,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModBloomResolution {
    #[default]
    Half,
    Quarter,
    Eighth,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModBloomProfile {
    pub resolution: ModBloomResolution,
    pub pixelated: bool,
}

/// `render.reflections.style`: the look of every fluid reflection layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModReflectionStyle {
    /// One reflection direction per water texel cell. The default.
    #[default]
    Pixel,
    /// The flat surface normal per pixel: a still mirror.
    Smooth,
}

impl ModReflectionStyle {
    /// Every style, in SDK declaration order.
    pub const ALL: [Self; 2] = [Self::Pixel, Self::Smooth];

    /// The authored spelling.
    pub const fn authored_name(self) -> &'static str {
        match self {
            Self::Pixel => "pixel",
            Self::Smooth => "smooth",
        }
    }

    /// The style an authored string names, if any.
    pub fn from_authored(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|style| style.authored_name() == name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModReflectionProfile {
    pub style: ModReflectionStyle,
}

/// `render.specular.style`: the shape of every world and mover highlight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModSpecularStyle {
    /// One highlight point per albedo texel. The default.
    #[default]
    Pixel,
    /// Every highlight input per pixel, so sharp texels crawl with the camera.
    Smooth,
}

impl ModSpecularStyle {
    /// Every style, in SDK declaration order.
    pub const ALL: [Self; 2] = [Self::Pixel, Self::Smooth];

    /// The authored spelling.
    pub const fn authored_name(self) -> &'static str {
        match self {
            Self::Pixel => "pixel",
            Self::Smooth => "smooth",
        }
    }

    /// The style an authored string names, if any.
    pub fn from_authored(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|style| style.authored_name() == name)
    }
}

/// `render.specular`: the authored specular highlight style. Local
/// presentation: never on the wire, in no digest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModSpecularProfile {
    pub style: ModSpecularStyle,
}

/// `render.ghosts`: how every ghost draw is made translucent. Local
/// presentation: never on the wire, in no digest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModGhostTransparency {
    /// Alpha blend at the presented opacity. The default.
    #[default]
    Blend,
    /// Screen-door: an ordered screen-space pattern keeps or discards each
    /// pixel at the presented opacity.
    Dither,
}

impl ModGhostTransparency {
    /// Every mode, in SDK declaration order.
    pub const ALL: [Self; 2] = [Self::Blend, Self::Dither];

    /// The authored spelling.
    pub const fn authored_name(self) -> &'static str {
        match self {
            Self::Blend => "blend",
            Self::Dither => "dither",
        }
    }

    /// The mode an authored string names, if any.
    pub fn from_authored(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.authored_name() == name)
    }
}

/// `render.particles`: the grid every pixel-look particle is drawn on. Local
/// presentation: never on the wire, in no digest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModParticleProfile {
    /// Sprite pixels in a metre of the world.
    pub pixels_per_meter: f32,
}

impl ModParticleProfile {
    /// The most pixels a metre may hold: far finer than a screen resolves.
    pub const MAX_PIXELS_PER_METER: f32 = 4096.0;

    /// The profile an authored `pixelsPerMeter` names, if it is finite, above 0
    /// and at most [`Self::MAX_PIXELS_PER_METER`].
    pub fn from_authored(pixels_per_meter: f64) -> Option<Self> {
        let pixels_per_meter = pixels_per_meter as f32;
        (pixels_per_meter > 0.0 && pixels_per_meter <= Self::MAX_PIXELS_PER_METER)
            .then_some(Self { pixels_per_meter })
    }
}

impl Default for ModParticleProfile {
    fn default() -> Self {
        Self {
            pixels_per_meter: 32.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModRenderProfile {
    pub bloom: ModBloomProfile,
    pub reflections: ModReflectionProfile,
    pub specular: ModSpecularProfile,
    pub ghosts: ModGhostTransparency,
    pub particles: ModParticleProfile,
}

/// Mod-global static defaults for authored kinematic movers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModMoverDefaults {
    pub auto_close_ms: f32,
}

/// Falloff shape between an attenuation's minimum and maximum distance.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModAttenuationCurve {
    #[default]
    Linear,
    Quadratic,
}

/// Mod-wide distance attenuation for positional sounds, parsed from
/// `audio.attenuation`. Mirrors the audio crate's `Attenuation` without
/// depending on it; the binary converts between the two at one chokepoint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModAttenuation {
    /// Distance at and below which a sound plays at full level, in metres.
    pub min_distance: f32,
    /// Distance at and beyond which a sound is silent, in metres.
    pub max_distance: f32,
    pub curve: ModAttenuationCurve,
}

impl ModAttenuation {
    /// Engine seed used when the manifest omits the block or authors a
    /// malformed value (`scripting.md` §1: expose the axis, seed the default).
    pub const DEFAULT: Self = Self {
        min_distance: 2.0,
        max_distance: 60.0,
        curve: ModAttenuationCurve::Linear,
    };
}

impl Default for ModAttenuation {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The Ghost bus mix, parsed from `audio.ghost`. Mirrors the audio crate's
/// `GhostBusProfile` without depending on it; the binary converts between the
/// two at one chokepoint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModGhostAudio {
    /// Linear `0..=1`, on the perceptual volume taper; 0 silences the bus.
    pub volume: f32,
    /// High-pass cutoff in Hz, within the cutoff range and below `low_pass_hz`.
    pub high_pass_hz: f32,
    /// Low-pass cutoff in Hz, within the cutoff range and above `high_pass_hz`.
    pub low_pass_hz: f32,
    /// Distortion drive `0..=1`; 0 applies no distortion.
    pub drive: f32,
}

impl ModGhostAudio {
    /// The engine floor: band-limited, quieter than SFX and undistorted, a
    /// neutral echo rather than any game's taste. The single source of these
    /// values: a manifest field it omits, a malformed `audio.ghost`, and a
    /// resolved profile whose cutoffs cross all fall back to it.
    pub const FLOOR: Self = Self {
        volume: 0.6,
        high_pass_hz: 200.0,
        low_pass_hz: 4000.0,
        drive: 0.0,
    };

    /// Lowest accepted filter cutoff, in Hz.
    pub const MIN_CUTOFF_HZ: f32 = 20.0;
    /// Highest accepted filter cutoff, in Hz.
    pub const MAX_CUTOFF_HZ: f32 = 20_000.0;
}

impl Default for ModGhostAudio {
    fn default() -> Self {
        Self::FLOOR
    }
}

/// Mod-global audio preferences parsed from the optional `audio` manifest
/// object. Omission or malformed values normalize to the engine seed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ModAudioProfile {
    pub attenuation: ModAttenuation,
    /// The Ghost bus profile from `audio.ghost`; the floor when omitted.
    pub ghost: ModGhostAudio,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ModManifestResult {
    pub name: String,
    /// Stable mod namespace used for connection admission. This is declared by
    /// the author, not a security mechanism.
    pub id: String,
    /// Required display and diagnostic version. Admission never compares it.
    pub version: String,
    /// Static mod-owned render preferences parsed from `render`. Omission or
    /// malformed optional fields normalize to the current renderer defaults.
    pub render: ModRenderProfile,
    /// Static defaults parsed from the optional `movers` manifest object.
    /// Per-mover authored KVP values take precedence during level install.
    pub movers: ModMoverDefaults,
    /// Mod-global audio preferences parsed from the optional `audio` object.
    /// Malformed values warn and fall back to the engine seed.
    pub audio: ModAudioProfile,
    /// The author's optional `input` block: commands, default bindings, and
    /// glyph art. `None` when the manifest has no block (the engine table
    /// applies). Malformed parts warn and degrade; never fatal.
    pub input: Option<ModInputBlock>,
    /// Mod-global weapon-switching rules. Omission resolves to the engine
    /// compatibility defaults before this manifest is committed.
    pub switching: SwitchingDescriptor,
    /// Optional mod-global NPC life-state defaults.
    pub default_npc_life_states: Option<postretro_entities::LifeStatesDescriptor>,
    pub corpse_budget: Option<u32>,
    /// Optional mod-global first-person weapon placement. Per-weapon placement
    /// overrides this whole descriptor at the render seam; no field merging is
    /// performed.
    pub default_weapon_placement: Option<WeaponPlacementDescriptor>,
    /// What becomes of weapons players drop.
    pub dropped_wieldables: DroppedWieldables,
    /// How item points hand their items out, where a point's own key is blank.
    pub item_spawns: ItemSpawns,
    /// Optional mod-global first-person motion profile. Each weapon's own
    /// groups override it one by one where the profile resolves.
    pub default_viewmodel_motion: Option<ViewmodelMotionDescriptor>,
    /// Entity-type descriptors returned by the mod manifest. Empty when the
    /// returned object omits the `entities` field. Drained into `DataRegistry`
    /// by the boot caller after `run_mod_init` returns.
    pub entities: Vec<EntityTypeDescriptor>,
    /// Validated manifest faction names. This is engine-global content; its
    /// manifest-order indices are resolved onto `entities` only when the
    /// manifest atomically drains into `DataRegistry`.
    pub factions: FactionRegistry,
    /// Authored directional faction relationships from the manifest's
    /// `sentiment` field. The parser validates these names and resolves their
    /// values into [`Self::factions`] before returning this manifest; retaining
    /// the source descriptors keeps the normalized result's public field
    /// inventory aligned with the manifest SDK surface.
    pub sentiment: Vec<FactionSentimentDescriptor>,
    /// Optional manifest-wide default rate for live faction sentiment to ease
    /// back toward its immutable authored baseline. Omission is normalized to
    /// zero (hold) and the resolved value also lives in [`Self::factions`].
    pub faction_sentiment_decay: f32,
    /// Parallel source names for the optional `components.faction` entry on
    /// each descriptor. Private runtime plumbing keeps named authoring out of
    /// `EntityTypeDescriptor`, whose `faction` field is resolved f32 storage.
    pub entity_faction_names: Vec<Option<String>>,
    /// Manifest `fluids`, indexed by declaration order. Out-of-range entries
    /// and later duplicate names were warned and dropped at drain; the rest of
    /// the manifest stands.
    pub fluids: FluidRegistry,
    /// Manifest `ghostStyles`, in declaration order, each field resolved
    /// against the floor style. Malformed entries and later duplicate names
    /// were warned and dropped at drain; the rest of the manifest stands.
    pub ghost_styles: GhostStyleRegistry,
    /// Manifest `particles`, in declaration order. Malformed effects and later
    /// duplicate names were warned and dropped at drain; the rest stands.
    pub particles: ParticleEffectRegistry,
    /// Manifest `surfaces`, by the same rule. Rows naming an unregistered
    /// damage type were dropped too.
    pub surfaces: SurfaceRegistry,
    /// Manifest `impact`: how a texture no surface claims, and a body that says
    /// nothing, answer a hit.
    pub impact_defaults: ImpactDefaults,
    /// UI trees registered via the mod manifest's `uiTrees` field (each a name +
    /// `AnchoredTree` + optional `alwaysOn` / `hideBelow`). Empty when absent. A malformed entry is
    /// logged and skipped at parse time (`ui.md` §1.1). Drained into the app-side
    /// `UiTreeRegistry` at `ScopeTier::Mod` by the boot caller in `main.rs`.
    pub ui_trees: Vec<RegisteredUiTree>,
    /// Passive presentation templates registered through `ModManifest.presentationTemplates`.
    /// They are resolved by the impact planner and renderer; unlike UI trees,
    /// they never enter the modal/input registry.
    pub presentation_templates: Vec<PresentationTemplate>,
    /// Fact-driven passive overlay bindings. Their runtime state is owned by
    /// the app-side presentation pool, never the retained UI tree registry.
    pub presentation_overlays: Vec<PresentationOverlay>,
    /// Theme tokens from the mod manifest's `theme` field. Default (empty) when
    /// absent. Drained into the `ThemeDescriptor` merge by the boot caller.
    pub theme: ModThemeTokens,
    /// Mod frontend declaration from the manifest's `frontend` field. A
    /// successful staged mod-init commit replaces this snapshot whole; omission
    /// returns the app to its fallback frontend.
    pub frontend: Option<Frontend>,
    /// Mod UI images from the manifest's `uiImages` field: image registry key
    /// → mod-relative PNG path. Names under `engine/` and paths that leave the
    /// mod root were warned and dropped at parse time; whether each file exists
    /// and decodes is checked when the app loads it. Replaced whole by a
    /// successful staged mod-init commit.
    pub ui_images: BTreeMap<String, String>,
    /// Mod-wide loading-screen declaration from the manifest's `loading`
    /// field. Default (empty pool) when absent or malformed. Replaced whole by a
    /// successful staged mod-init commit, like [`Self::frontend`].
    pub loading: ModLoading,
    /// Save-slot counts from the manifest's `saves` field. `None` when the
    /// mod declares no block: it gets one implicit character and one implicit
    /// run. Counts were clamped to the engine caps, or defaulted to 1, with a
    /// warning at parse time.
    pub saves: Option<SavesManifest>,
    /// Font assets (family → files) from the mod manifest's `fonts` field.
    /// Default (empty) when absent. The boot caller registers them with the
    /// session's font system.
    pub fonts: ModFontAssets,
    /// Map catalog entries from the mod manifest's `maps` field. Empty when absent.
    /// Drained into `DataRegistry` by the boot caller after `run_mod_init`
    /// returns.
    pub maps: Vec<ModMapEntry>,
    /// Engine-global reaction definitions from the mod manifest's `reactions`
    /// field. Empty when absent. Drained into `DataRegistry` by the boot caller.
    pub reactions: Vec<ScopedReaction>,
    /// Pure impact-policy declarations from the mod manifest's `events` field.
    /// Task 5 owns committing and composing these descriptors at the impact
    /// dispatch chokepoint.
    pub events: Vec<ImpactEventDescriptor>,
    /// Engine-global crossing definitions from the mod manifest's `crossings`
    /// field. Empty when absent. Drained into `DataRegistry` by the boot caller.
    pub crossings: Vec<ScopedCrossing>,
    pub trigger_events: Vec<TriggerEventDescriptor>,
    /// NPC lifecycle event descriptors declared by the mod.
    pub npc_events: Vec<postretro_entities::NpcEventDescriptor>,
    /// Engine-global player events from the mod manifest's `playerEvents`
    /// field, each scoped by its own `levels`. Drained into `DataRegistry` by
    /// the boot caller.
    pub player_events: Vec<PlayerEventDescriptor>,
    /// Engine-global trigger-pool definitions from the mod manifest's
    /// `triggerPools` field. Drained into `DataRegistry` by the boot caller;
    /// staged reload replaces the definition snapshot but never re-arms a
    /// live level.
    pub trigger_pools: Vec<TriggerPoolDescriptor>,
    /// Validated state-store declarations collected during this mod-init
    /// attempt. This is engine metadata, not a `ModManifest` script field.
    pub store_declarations: StoreDeclarationSet,
    /// The registered damage vocabulary: `defenseLayers`, `damageTypes` and
    /// `defaultDamageType`. Every descriptor's layer and resist names were
    /// checked against it before this result was returned.
    pub defense: postretro_foundation::defense::DefenseVocabulary,
    /// The registered attack tokens and budget profiles: `attackTokens` and
    /// `attackBudgets`. Every attack's `draws` were checked against it
    /// before this result was returned.
    pub attack_budgets: postretro_foundation::attack_budget::AttackBudgetVocabulary,
    /// The registered carried resources (`defineMod({ resources })`).
    pub resources: postretro_foundation::resources::ResourceVocabulary,
    /// What the mod sells (`defineMod({ transactions })`). Everything a
    /// transaction names, and everything that names one, was checked before this
    /// result was returned.
    pub transactions: postretro_foundation::transactions::TransactionVocabulary,
    /// What a menu may ask for besides a sale (`defineMod({ playerRequests })`).
    pub player_requests: postretro_foundation::player_requests::PlayerRequestVocabulary,
}

/// Fail load on a fluid `status` that is not a handle of a status `defineMod`
/// registers, naming the fluid.
pub(crate) fn check_fluid_status_references(
    fluids: &postretro_foundation::data_descriptors::FluidRegistry,
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
) -> Result<(), String> {
    for fluid in fluids.descriptors() {
        if let Some(status) = &fluid.status {
            vocabulary.check_status(&format!("fluids[\"{}\"].status", fluid.name), status)?;
        }
    }
    Ok(())
}

impl ModManifestResult {
    /// Resolve the validated faction names onto their descriptor scalar slots
    /// immediately before the manifest drains into the durable registry.
    pub fn resolve_entity_faction_indices(&mut self) -> Result<(), String> {
        resolve_entity_faction_indices(
            &self.factions,
            &mut self.entities,
            &self.entity_faction_names,
        )
    }
}

/// Resolve the source names retained beside a manifest descriptor snapshot.
/// Kept free of the full manifest so staged hot reload can use the same commit
/// step after crossing its worker-thread boundary.
pub fn resolve_entity_faction_indices(
    factions: &FactionRegistry,
    entities: &mut [EntityTypeDescriptor],
    entity_faction_names: &[Option<String>],
) -> Result<(), String> {
    if entities.len() != entity_faction_names.len() {
        return Err(format!(
            "entity faction assignment count {} does not match descriptor count {}",
            entity_faction_names.len(),
            entities.len(),
        ));
    }
    for (index, (descriptor, faction_name)) in
        entities.iter_mut().zip(entity_faction_names).enumerate()
    {
        descriptor.faction = match faction_name {
            Some(_) if descriptor.movement.is_some() => {
                return Err(format!(
                    "entities[{index}]: {}",
                    crate::data_descriptors::player_descriptor_faction_error(
                        descriptor.canonical_name.as_deref()
                    )
                ));
            }
            Some(name) => Some(factions.resolve_name(name).ok_or_else(|| {
                format!("entities[{index}].components.faction `{name}` is undeclared")
            })?),
            None => None,
        };
    }
    Ok(())
}

/// Aggregated reload signal returned by
/// [`ScriptRuntime::drain_reload_requests`]. Defined here (rather than under
/// the debug-only `watcher` module) so release builds can refer to it
/// without `cfg` gates at every call site.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ReloadSummary {
    /// At least one changed path matched the active mod-init dependency set;
    /// the engine should queue a staged manifest build.
    pub mod_init: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StagedManifestCommitOutcome {
    Committed {
        generation: u64,
        descriptor_count: usize,
        applied_actions: usize,
        dropped_missing_targets: usize,
        /// Live movement components replaced or removed by this commit.
        /// Consumers use entity identity to invalidate derived state without
        /// treating descriptor refresh as a gameplay transition.
        changed_movement_entities: Vec<EntityId>,
    },
    DiscardedStale {
        generation: u64,
        latest_requested: Option<u64>,
    },
    FailedBuild {
        generation: u64,
    },
    Rejected {
        generation: u64,
        reason: String,
    },
    ReleaseNoop,
}

#[cfg(debug_assertions)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ActiveModInitDependencies {
    mod_root: PathBuf,
    state: ActiveModInitDependencyState,
}

#[cfg(debug_assertions)]
#[derive(Clone, Debug, PartialEq, Eq)]
enum ActiveModInitDependencyState {
    Active {
        dependencies: BTreeSet<PathBuf>,
    },
    NoStartScript {
        candidate_entries: BTreeSet<PathBuf>,
    },
}

#[cfg(debug_assertions)]
impl ActiveModInitDependencies {
    pub(super) fn from_dependencies<'a>(
        mod_root: &Path,
        dependency_paths: impl IntoIterator<Item = &'a PathBuf>,
    ) -> Result<Self, String> {
        let mod_root = normalize_existing_path(mod_root)?;
        let mut dependencies = BTreeSet::new();
        for path in dependency_paths {
            let normalized = normalize_changed_path(path)?;
            // Out-of-root deps (e.g. shared `sdk/behaviors/` code) are dropped, not
            // committed: editing them will not hot-reload, but they must not fail the
            // whole staged build and disable hot reload for the in-root mod scripts.
            if !normalized.starts_with(&mod_root) {
                log::debug!(
                    "[Scripting] dependency `{}` dropped: outside active mod root `{}`; edits to it will not trigger hot reload",
                    normalized.display(),
                    mod_root.display(),
                );
                continue;
            }
            dependencies.insert(normalized);
        }
        Ok(Self {
            mod_root,
            state: ActiveModInitDependencyState::Active { dependencies },
        })
    }

    pub(super) fn no_start_script(mod_root: &Path) -> Result<Self, String> {
        let mod_root = normalize_existing_path(mod_root)?;
        let candidate_entries = candidate_start_script_paths(&mod_root);
        Ok(Self {
            mod_root,
            state: ActiveModInitDependencyState::NoStartScript { candidate_entries },
        })
    }

    pub(super) fn len(&self) -> usize {
        match &self.state {
            ActiveModInitDependencyState::Active { dependencies } => dependencies.len(),
            ActiveModInitDependencyState::NoStartScript { candidate_entries } => {
                candidate_entries.len()
            }
        }
    }

    pub(super) fn changed_paths_affect_mod_init(&self, paths: &[PathBuf]) -> bool {
        let mut matched = false;
        for raw_path in paths {
            let normalized = match normalize_changed_path(raw_path) {
                Ok(path) => path,
                Err(err) => {
                    log::debug!(
                        "[Scripting] changed path `{}` ignored: could not normalize path: {err}",
                        raw_path.display(),
                    );
                    continue;
                }
            };

            if !normalized.starts_with(&self.mod_root) {
                log::debug!(
                    "[Scripting] changed path `{}` ignored: outside active mod root `{}`",
                    normalized.display(),
                    self.mod_root.display(),
                );
                continue;
            }

            match &self.state {
                ActiveModInitDependencyState::Active { dependencies } => {
                    if dependencies.contains(&normalized) {
                        log::debug!(
                            "[Scripting] changed path `{}` triggers staged mod-init: active dependency",
                            normalized.display(),
                        );
                        matched = true;
                    } else {
                        log::debug!(
                            "[Scripting] changed path `{}` ignored: not in active mod-init dependency set",
                            normalized.display(),
                        );
                    }
                }
                ActiveModInitDependencyState::NoStartScript { candidate_entries } => {
                    if candidate_entries.contains(&normalized) {
                        log::debug!(
                            "[Scripting] changed path `{}` triggers staged mod-init: start-script appeared after debug no-op",
                            normalized.display(),
                        );
                        matched = true;
                    } else {
                        log::debug!(
                            "[Scripting] changed path `{}` ignored: no active start-script and not an entry candidate",
                            normalized.display(),
                        );
                    }
                }
            }
        }
        matched
    }
}

#[cfg(debug_assertions)]
fn candidate_start_script_paths(mod_root: &Path) -> BTreeSet<PathBuf> {
    ["start-script.ts", "start-script.js", "start-script.luau"]
        .into_iter()
        .map(|name| mod_root.join(name))
        .collect()
}

#[cfg(debug_assertions)]
fn normalize_existing_path(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|e| format!("failed to canonicalize `{}`: {e}", path.display()))
}

#[cfg(debug_assertions)]
pub(super) fn normalize_changed_path(path: &Path) -> Result<PathBuf, String> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("failed to read current directory: {e}"))?
            .join(path)
    };

    if let Ok(canonical) = absolute.canonicalize() {
        return Ok(canonical);
    }

    let mut probe = absolute.clone();
    let mut missing_segments: Vec<OsString> = Vec::new();
    loop {
        if probe.exists() {
            let mut normalized = probe
                .canonicalize()
                .map_err(|e| format!("failed to canonicalize `{}`: {e}", probe.display()))?;
            for segment in missing_segments.iter().rev() {
                normalized.push(segment);
            }
            return Ok(normalized);
        }

        if let Some(name) = probe.file_name() {
            missing_segments.push(name.to_os_string());
        }

        if !probe.pop() {
            break;
        }
    }

    Err(format!(
        "no existing parent found while normalizing `{}`",
        path.display()
    ))
}

/// Which scripting scope a given call targets. The subsystem-level `Which`
/// types (QuickJS, Luau) are private to their modules; this is the
/// engine-facing selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Definition,
}

impl From<Which> for LuauWhich {
    fn from(w: Which) -> Self {
        match w {
            Which::Definition => LuauWhich::Definition,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ScriptRuntimeConfig {
    pub quickjs: QuickJsConfig,
    pub luau: LuauConfig,
    /// Authoring tools may bypass the read-only identity gate while discovering
    /// declarations to mint. The default is deliberately enforcing.
    pub skip_identity_enforcement: bool,
    pub press_faults: PressFaultPolicy,
}

/// What becomes of a manifest with a button or `onCommit` that would change the
/// game. Either way the control does nothing when pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressFaultPolicy {
    /// Refuse it: boot stops, and a reload leaves the last good version running.
    Refuse,
    /// Log it and run on.
    LogAndRun,
}

impl Default for PressFaultPolicy {
    fn default() -> Self {
        if cfg!(debug_assertions) {
            Self::Refuse
        } else {
            Self::LogAndRun
        }
    }
}

impl PressFaultPolicy {
    pub(super) fn judge(self, fault: Option<String>) -> Result<(), String> {
        match (self, fault) {
            (_, None) => Ok(()),
            (Self::Refuse, Some(fault)) => Err(fault),
            (Self::LogAndRun, Some(fault)) => {
                log::error!("[UI] {fault}");
                Ok(())
            }
        }
    }
}

pub struct ScriptRuntime {
    pub(super) quickjs: QuickJsSubsystem,
    pub(super) luau: LuauSubsystem,
    /// Units of level VMs built, by [`Self::build_level_vm_unit`].
    pub(super) level_vm_units: std::cell::Cell<u64>,
    /// Validated mod manifest value, populated by `run_mod_init`.
    /// `None` until `run_mod_init` succeeds; in debug builds may also remain
    /// `None` if no `start-script.{js,luau}` was found at the mod root.
    pub(super) mod_manifest: Option<ModManifestResult>,
    /// Validated author-owned identity ledger captured by the latest successful
    /// declaration commit. Persistence and replicated-schema consumers must use
    /// this snapshot rather than re-reading `identity.json` mid-session.
    pub(super) store_identity: Option<crate::store_identity::StoreIdentityLedger>,
    /// Authored dotted slot names from the latest successful declaration
    /// commit. Kept separately because the live slot table retains removed
    /// declarations and the ledger deliberately retains orphan entries.
    pub(super) committed_store_slots: BTreeSet<String>,
    /// The subset of `committed_store_slots` declared `persist: "run"`,
    /// replaced and cleared with it on every declaration commit.
    pub(super) committed_run_scoped_slots: BTreeSet<String>,
    /// The first successfully committed mod identity. Admission, persistence,
    /// and replication keep this process-scoped value across later init attempts.
    pub(super) committed_mod_identity: Option<(String, String)>,
    /// Dev-mode hot-reload watcher. Debug builds only; release builds omit
    /// the field so `drain_reload_requests` is a no-op with no extra code.
    #[cfg(debug_assertions)]
    pub(super) watcher: Option<crate::watcher::ScriptWatcher>,
    #[cfg(debug_assertions)]
    pub(super) staged_manifest_lane: Option<StagedManifestBuildLane>,
    /// Generation of the latest staged build that committed. Requested
    /// generations that were stale, failed, or rejected never move it.
    #[cfg(debug_assertions)]
    pub(super) committed_staged_generation: Option<u64>,
    #[cfg(debug_assertions)]
    pub(super) active_mod_init_dependencies: Option<ActiveModInitDependencies>,
    /// Full descriptor snapshot from the latest staged reload whose mesh or
    /// weapon-presentation paths cannot safely affect the installed level.
    /// Promoted before the next model/attachment resource install.
    #[cfg(debug_assertions)]
    pub(super) deferred_mesh_descriptors: Option<Vec<EntityTypeDescriptor>>,
    pub(super) script_ctx: ScriptCtx,
    pub(super) cfg: ScriptRuntimeConfig,
}

/// Validate the stable identifier that a mod declares for connection admission.
///
/// The shared identifier helper deliberately remains broader: ammo resources
/// and weapon credit sources retain `:` in their grammar. Mod ids are also a
/// platform-data path component, so `.`-only values are unsafe here.
pub(crate) fn validate_mod_manifest_id(value: &str) -> Result<(), String> {
    postretro_foundation::validate_ascii_identifier("id", value)
        .map_err(|error| error.to_string())?;
    if value.contains(':') {
        return Err("`id` must not contain `:`".to_string());
    }
    if value.bytes().all(|byte| byte == b'.') {
        return Err("`id` must not contain only `.`".to_string());
    }
    Ok(())
}

/// Versions are display and diagnostic data only, so every non-empty string is
/// valid: this is deliberately not a semver parser.
pub(crate) fn validate_mod_manifest_version(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err("`version` must be non-empty".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_registry::FactionDescriptor;

    fn entity_descriptor(name: &str) -> EntityTypeDescriptor {
        EntityTypeDescriptor {
            life_states: None,
            ghost: false,
            faction: None,
            tolerance: None,
            canonical_name: Some(name.to_string()),
            inventory: None,
            light: None,
            emitter: None,
            npc_movement: None,
            movement: None,
            weapon: None,
            weapon_speed: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
            equipment: None,
            arms: None,
        }
    }

    #[test]
    fn resolved_faction_indices_keep_builtin_slots_and_manifest_order() {
        let factions = FactionRegistry::from_descriptors(vec![
            FactionDescriptor {
                name: "cabal".to_string(),
            },
            FactionDescriptor {
                name: "resistance".to_string(),
            },
        ])
        .expect("valid faction declarations");
        let mut entities = vec![
            entity_descriptor("cabal_grunt"),
            entity_descriptor("resistance_guard"),
        ];

        resolve_entity_faction_indices(
            &factions,
            &mut entities,
            &[Some("cabal".to_string()), Some("resistance".to_string())],
        )
        .expect("declared faction names resolve");

        assert_eq!(entities[0].faction, Some(2.0));
        assert_eq!(entities[1].faction, Some(3.0));
    }

    #[test]
    fn faction_resolution_maps_the_reserved_faction_names() {
        let mut entities = vec![
            entity_descriptor("companion"),
            entity_descriptor("default_grunt"),
        ];
        resolve_entity_faction_indices(
            &FactionRegistry::default(),
            &mut entities,
            &[
                Some(crate::data_registry::PLAYER_FACTION_NAME.to_string()),
                Some(crate::data_registry::DEFAULT_ENEMY_FACTION_NAME.to_string()),
            ],
        )
        .expect("reserved faction names resolve");

        assert_eq!(
            entities[0].faction,
            Some(crate::data_registry::PLAYER_FACTION_INDEX)
        );
        assert_eq!(
            entities[1].faction,
            Some(crate::data_registry::DEFAULT_ENEMY_FACTION_INDEX)
        );
    }

    #[test]
    fn faction_resolution_rejects_an_undeclared_name() {
        let mut entities = vec![entity_descriptor("unknown_grunt")];
        let error = resolve_entity_faction_indices(
            &FactionRegistry::default(),
            &mut entities,
            &[Some("missing".to_string())],
        )
        .expect_err("undeclared faction names must not reach descriptor storage");

        assert!(error.contains("undeclared"));
    }
}
