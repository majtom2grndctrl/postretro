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
use crate::data_descriptors::{
    EntityTypeDescriptor, FluidRegistry, GhostStyleRegistry, ImpactEventDescriptor, ModFontAssets,
    ModThemeTokens, PlayerEventDescriptor, PresentationOverlay, PresentationTemplate,
    RegisteredUiTree, SwitchingDescriptor, TriggerEventDescriptor, TriggerPoolDescriptor,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModRenderProfile {
    pub bloom: ModBloomProfile,
    pub reflections: ModReflectionProfile,
    pub specular: ModSpecularProfile,
    pub ghosts: ModGhostTransparency,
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
    /// Font assets (family → TTF path) from the mod manifest's `fonts` field.
    /// Default (empty) when absent. Installed via `register_ui_font` by the
    /// boot caller.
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
}

/// Fail load on a status `presentation.emitter` that is not an `emitter()`
/// value, naming the status.
pub(crate) fn check_status_presentation(
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
) -> Result<(), String> {
    for (index, status) in vocabulary.statuses.iter().enumerate() {
        let Some(emitter) = &status.presentation.emitter else {
            continue;
        };
        let mut emitter = emitter.clone();
        if let Some(object) = emitter.as_object_mut() {
            object.remove("kind");
        }
        serde_json::from_value::<
            postretro_entities::components::billboard_emitter::BillboardEmitterComponent,
        >(emitter)
        .map_err(|error| {
            format!("`statuses[{index}].presentation.emitter` is not an emitter() value: {error}")
        })?;
    }
    Ok(())
}

/// Fail load on a fluid `status` that is not a handle of a status `defineMod`
/// registers, naming the fluid. Also runs the status presentation check.
pub(crate) fn check_fluid_status_references(
    fluids: &postretro_foundation::data_descriptors::FluidRegistry,
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
) -> Result<(), String> {
    for fluid in fluids.descriptors() {
        if let Some(status) = &fluid.status {
            vocabulary.check_status(&format!("fluids[\"{}\"].status", fluid.name), status)?;
        }
    }
    // Checked here, beside the other cross-checks every mod-init path runs.
    check_status_presentation(vocabulary)
}

/// Check every descriptor's layer and resist names, every weapon's and attack
/// mode's damage type, and every attack's `draws`, against the registered
/// vocabularies, naming the failing key path. Runs the mod-wide attack-mode
/// merge first.
pub(crate) fn check_entity_defense_references(
    entities: &[EntityTypeDescriptor],
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
    attack_budgets: &postretro_foundation::attack_budget::AttackBudgetVocabulary,
) -> Result<(), String> {
    check_attack_mode_declarations(entities)?;
    for (index, descriptor) in entities.iter().enumerate() {
        let components = format!("entities[{index}].components");
        if let Some(health) = &descriptor.health {
            vocabulary.check_health(&format!("{components}.health"), health)?;
        }
        if let Some(weapon) = &descriptor.weapon {
            if let Some(handle) = &weapon.damage_type {
                vocabulary.check_damage_type(&format!("{components}.weapon.damageType"), handle)?;
            }
            for (position, mode) in weapon.modes.iter().enumerate() {
                if let Some(handle) = &mode.damage_type {
                    vocabulary.check_damage_type(
                        &format!("{components}.weapon.modes[{position}].damageType"),
                        handle,
                    )?;
                }
            }
        }
        if let Some(behavior) = &descriptor.behavior {
            // A brain guard's `defense(h)` reads the entity's own layer by name.
            if let Ok(graph) = serde_json::to_value(behavior) {
                check_guard_layer_reads(&graph, &format!("{components}.behavior"), vocabulary)?;
                // `attackTurnHeld(a)` and `attackTurnFree(a)` name one of the
                // archetype's own attacks.
                check_guard_attack_turn_reads(
                    &graph,
                    &format!("{components}.behavior"),
                    &behavior.attacks,
                )?;
            }
            for (name, attack) in &behavior.attacks {
                if let Some(handle) = &attack.damage_type {
                    vocabulary.check_damage_type(
                        &format!("{components}.behavior.attacks.{name}.damageType"),
                        handle,
                    )?;
                }
                attack_budgets.check_draws(
                    &format!("{components}.behavior.attacks.{name}.draws"),
                    attack.draws.as_deref(),
                )?;
            }
        }
    }
    Ok(())
}

/// Load learns attack modes from weapons' lists: one name is one mode
/// game-wide, so every weapon listing a name must list an equal declaration.
/// A differing one fails load, naming both sites.
fn check_attack_mode_declarations(entities: &[EntityTypeDescriptor]) -> Result<(), String> {
    let mut first: BTreeMap<&str, (&postretro_foundation::AttackModeDescriptor, String)> =
        BTreeMap::new();
    for (index, descriptor) in entities.iter().enumerate() {
        let Some(weapon) = &descriptor.weapon else {
            continue;
        };
        let owner = descriptor.canonical_name.as_deref().unwrap_or("<unnamed>");
        for (position, mode) in weapon.modes.iter().enumerate() {
            let site =
                format!("entities[{index}].components.weapon.modes[{position}]` (`{owner}`)");
            match first.get(mode.name.as_str()) {
                Some((declared, at)) if *declared != mode => {
                    return Err(format!(
                        "`{site} declares attack mode \"{}\" differently from `{at}; one name is one mode, so every weapon listing it must list the same declaration",
                        mode.name
                    ));
                }
                Some(_) => {}
                None => {
                    first.insert(mode.name.as_str(), (mode, site));
                }
            }
        }
    }
    Ok(())
}

/// Fail load, naming the key path, on a `@defense.<layer>` guard input whose
/// layer no `defineMod` registers, or a `@status.<status>` input whose status
/// none registers.
fn check_guard_layer_reads(
    value: &serde_json::Value,
    path: &str,
    vocabulary: &postretro_foundation::defense::DefenseVocabulary,
) -> Result<(), String> {
    match value {
        serde_json::Value::Object(object) => {
            if object.get("op").and_then(serde_json::Value::as_str) == Some("input")
                && let Some(name) = object.get("name").and_then(serde_json::Value::as_str)
                && name.starts_with(postretro_foundation::defense::DEFENSE_INPUT_PREFIX)
            {
                let layer = postretro_foundation::defense::defense_input(name)
                    .map(|(layer, _)| layer)
                    .filter(|layer| vocabulary.layer_index(layer).is_some());
                if layer.is_none() {
                    return Err(format!(
                        "`{path}` reads `{name}`, which names no defense layer `defineMod` registers"
                    ));
                }
            }
            if object.get("op").and_then(serde_json::Value::as_str) == Some("input")
                && let Some(name) = object.get("name").and_then(serde_json::Value::as_str)
                && let Some(status) =
                    name.strip_prefix(postretro_foundation::status::STATUS_INPUT_PREFIX)
                && vocabulary.status_index(status).is_none()
            {
                return Err(format!(
                    "`{path}` reads `{name}`, which names no status `defineMod` registers"
                ));
            }
            for (key, child) in object {
                check_guard_layer_reads(child, &format!("{path}.{key}"), vocabulary)?;
            }
            Ok(())
        }
        serde_json::Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                check_guard_layer_reads(child, &format!("{path}[{index}]"), vocabulary)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Fail load, naming the key path, on an `@attackTurnHeld.<attack>` or
/// `@attackTurnFree.<attack>` guard input whose attack the archetype's
/// `behavior.attacks` does not declare.
fn check_guard_attack_turn_reads(
    value: &serde_json::Value,
    path: &str,
    attacks: &std::collections::BTreeMap<String, postretro_foundation::AttackParams>,
) -> Result<(), String> {
    match value {
        serde_json::Value::Object(object) => {
            if object.get("op").and_then(serde_json::Value::as_str) == Some("input")
                && let Some(name) = object.get("name").and_then(serde_json::Value::as_str)
                && let Some(attack) = postretro_foundation::attack_turn_input(name)
                && !attacks.contains_key(attack)
            {
                return Err(format!(
                    "`{path}` reads `{name}`, which names no attack in this archetype's `behavior.attacks`"
                ));
            }
            for (key, child) in object {
                check_guard_attack_turn_reads(child, &format!("{path}.{key}"), attacks)?;
            }
            Ok(())
        }
        serde_json::Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                check_guard_attack_turn_reads(child, &format!("{path}[{index}]"), attacks)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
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
            Some(name) => Some(factions.index_for_name(name).ok_or_else(|| {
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
}

pub struct ScriptRuntime {
    pub(super) quickjs: QuickJsSubsystem,
    pub(super) luau: LuauSubsystem,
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
            movement: None,
            weapon: None,
            touchable: None,
            mesh: None,
            health: None,
            behavior: None,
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

#[cfg(test)]
mod guard_attack_turn_read_tests {
    use super::check_guard_attack_turn_reads;
    use postretro_foundation::AttackParams;
    use std::collections::BTreeMap;

    // `attackTurnHeld(a)` / `attackTurnFree(a)` naming no attack of the
    // archetype fails load naming the key path.
    #[test]
    fn attack_turn_reads_naming_no_archetype_attack_fail_load() {
        let attacks = BTreeMap::from([(
            "slam".to_string(),
            AttackParams {
                weapon: None,
                damage: Some(8.0),
                max_range: Some(2.0),
                cooldown_ms: Some(1000.0),
                engagement_radius: None,
                standoff_distance: None,
                queue_range: None,
                sound: None,
                damage_type: None,
                draws: None,
                mode: None,
            },
        )]);
        let guard = |name: &str| {
            serde_json::json!({ "transitions": { "idle": [
                { "when": { "op": "and", "a": { "op": "input", "name": "@brain.hasTarget" }, "b": { "op": "input", "name": name } } }
            ] } })
        };
        for name in ["@attackTurnHeld.slam", "@attackTurnFree.slam"] {
            assert_eq!(
                check_guard_attack_turn_reads(&guard(name), "behavior", &attacks),
                Ok(())
            );
        }
        for name in ["@attackTurnHeld.jab", "@attackTurnFree.jab"] {
            let error =
                check_guard_attack_turn_reads(&guard(name), "behavior", &attacks).unwrap_err();
            assert!(
                error.starts_with("`behavior.transitions.idle[0].when.b` reads"),
                "{error}"
            );
            assert!(error.contains(name), "{error}");
        }
    }
}

#[cfg(test)]
mod guard_layer_read_tests {
    use super::check_guard_layer_reads;
    use postretro_foundation::defense::DefenseVocabulary;

    // A brain guard's `defense(h)` of an unregistered layer, or of a bad
    // reference, fails load naming the key path.
    #[test]
    fn brain_guard_layer_read_of_an_unregistered_layer_fails_load() {
        let vocabulary = DefenseVocabulary {
            layers: vec!["armor".to_string()],
            ..Default::default()
        };
        let guard = |name: &str| {
            serde_json::json!({ "graph": { "transitions": [
                { "when": { "op": "le", "a": { "op": "input", "name": name }, "b": { "op": "const", "value": 0 } } }
            ] } })
        };
        assert_eq!(
            check_guard_layer_reads(&guard("@defense.armor"), "behavior", &vocabulary),
            Ok(())
        );
        for name in ["@defense.shield", "@defense.@invalid.capacity"] {
            let error = check_guard_layer_reads(&guard(name), "behavior", &vocabulary).unwrap_err();
            assert!(
                error.starts_with("`behavior.graph.transitions[0].when.a` reads"),
                "{error}"
            );
        }
    }
    // A brain guard's `hasStatus(h)` of a status `defineMod` does not register
    // fails load naming the key path, as a bad layer read does.
    #[test]
    fn brain_guard_status_read_of_an_unregistered_status_fails_load() {
        let vocabulary = DefenseVocabulary {
            statuses: postretro_foundation::status::parse_statuses(
                Some(&serde_json::json!([
                    { "kind": "status", "name": "burning", "damage": 1, "tickMs": 500 }
                ])),
                |_| None,
            )
            .unwrap(),
            ..Default::default()
        };
        let guard = |name: &str| {
            serde_json::json!({ "graph": { "transitions": [
                { "when": { "op": "input", "name": name } }
            ] } })
        };
        assert_eq!(
            check_guard_layer_reads(&guard("@status.burning"), "behavior", &vocabulary),
            Ok(())
        );
        for name in ["@status.ice", "@status.@invalid"] {
            let error = check_guard_layer_reads(&guard(name), "behavior", &vocabulary).unwrap_err();
            assert!(
                error.starts_with("`behavior.graph.transitions[0].when` reads")
                    && error.contains("no status"),
                "{error}"
            );
        }
    }
}
