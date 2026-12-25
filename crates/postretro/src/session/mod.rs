// Live session-lifetime runtime container, built after the first visible frame.
// Owns EVERY session-lifetime field: the input/UI/modal group, the scripting core
// (script context + runtime, registries, and every system that captures a
// `ScriptCtx` clone or a registry reference), the player options + settings path,
// the committed frontend declaration, the net endpoint, the audio subsystem, and
// (dev-tools) the debug-UI state, and host-local seat/session-roster state.
// `Session::build` is the sole session construction site; `App` holds only
// boot-lifetime fields plus `session: Option<Session>`.
// Building the script tranche here moves the heaviest startup init
// (`ScriptCtx::new` / `register_all` / `ScriptRuntime::new`) behind first pixels.
// See: context/lib/boot_sequence.md §1 (Deferred-session boundary and single commit)

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use postretro_entities::ScriptCtx;

use crate::impact_policy::ImpactPolicyRuntime;
use crate::input;
#[cfg(feature = "dev-tools")]
use crate::render;
use crate::scripting::builtins::{
    ClassnameDispatch, register_builtins as register_builtin_classnames,
};
use crate::scripting::primitives::light::{
    register_light_reaction_primitives, register_sequenced_light_primitives,
};
use crate::scripting::primitives::register_all;
use crate::scripting::reactions::registry::{
    ReactionPrimitiveRegistry, register_emissive_reaction_primitives,
    register_emitter_reaction_primitives, register_fog_reaction_primitives,
    register_grant_reactions, register_mover_reaction_primitives,
    register_npc_state_reaction_primitives, register_sequenced_emissive_primitives,
    register_sequenced_fog_primitives, register_sequenced_mover_primitives,
    register_sequenced_spawner_primitives, register_sequenced_trap_primitives,
    register_sequenced_trigger_primitives, register_spawner_reaction_primitives,
    register_trigger_reaction_primitives,
};
use crate::scripting::reactions::system_commands::{
    SystemReactionRegistry, register_system_reaction_primitives,
};
use crate::scripting::state_persistence::{PerOwnerSaveTimer, PersistedState, StateStoreLifecycle};
use crate::scripting_systems;
use crate::startup::StartupTimings;
use crate::{netcode, options};
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::reaction_dispatch::{
    ProgressTracker, validate_scoped_sequence_primitives,
};
use postretro_scripting_core::runtime::Frontend;
use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
use postretro_scripting_core::state_crossings::CrossingDetector;

pub(crate) mod level_streaming;
pub(crate) mod lightmap_residency;
mod lightmap_streaming_diagnostics;
pub(crate) mod net_entry;
pub(crate) mod occupancy_families;
pub(crate) mod players;
pub(crate) mod probe_residency;
pub(crate) mod progress_save;
pub(crate) mod role_state;
pub(crate) mod saves;
mod sh_async_workers;
pub(crate) mod sh_residency;
mod sh_streaming_diagnostics;
pub(crate) mod store_saves;
mod streaming_window_events;
use level_streaming::SessionStreaming;

/// Live session-lifetime container, held on `App` as `Option<Session>` and built
/// once after first pixels by [`Session::build`]. Owns EVERY session-lifetime
/// field; none can be named while `App.session` is `None` (boot phase).
/// `Session::build` is the sole session construction site — there is no transient
/// pre-window construction bundle. `App` holds only boot-lifetime fields plus
/// `session: Option<Session>`. Also owns host-local seat/session-roster state;
/// connected clients receive its roster projection (seat, connection, name,
/// status) from the endpoint.
/// See: context/lib/boot_sequence.md §1.
pub(crate) struct Session {
    /// Keyboard/mouse/gamepad action state. Seeded at build with the loaded
    /// look preferences. See: context/lib/input.md
    pub(crate) input_system: input::InputSystem,

    /// Binding layers (author, player, swap) and the effective table the
    /// input system runs. Rebuilt by `App::refresh_effective_bindings`.
    pub(crate) bindings: input::BindingState,

    /// The mod's glyph art the renderer holds.
    pub(crate) glyph_art: crate::app::glyph_art::GlyphArtState,

    /// The mod's `uiImages` and the engine's images the renderer holds.
    pub(crate) mod_ui_images: crate::app::ui_images::ModUiImages,

    /// The committed mod loading pool and the load the screen is showing.
    pub(crate) loading_screen: crate::startup::loading_screen::LoadingScreenState,

    /// The device family glyphs follow, settled once per frame.
    pub(crate) device_family: input::DeviceFamilyTracker,

    /// The engine controls panel's capture prompt and pending conflict.
    pub(crate) controls: crate::app::controls_panel::ControlsPanelState,

    /// Slider steps and drag values queued this frame, applied at the command
    /// drain.
    pub(crate) pending_slider_writes: Vec<input::SliderWrite>,

    /// Per-tick gameplay-input latch; neutralized while a modal captures input.
    pub(crate) gameplay_input_latch: input::GameplayInputLatch,

    /// Input-stage UI-dispatch seam (capture vs. passthrough).
    /// See: context/lib/input.md
    pub(crate) ui_dispatch: input::UiDispatch,

    /// Gamepad subsystem. Inner `Option` encodes runtime absence (no pad / gilrs
    /// init failure) — distinct from "session not yet installed."
    pub(crate) gamepad_system: Option<input::gamepad::GamepadSystem>,

    /// Coarse keyboard/mouse focus owner. Drives pointer-lock acquire/release.
    /// See: context/lib/input.md
    pub(crate) input_focus: input::InputFocus,

    /// UI focus engine: moves focus through the top stack tree, runs the
    /// hold-to-repeat clock, yields the focused node id. See: context/lib/ui.md §4.
    pub(crate) ui_focus: input::UiFocusEngine,

    /// The focus rect list the renderer exported for the top tree LAST frame.
    /// Inner `Option` encodes "not exported yet," not "session not installed."
    /// See: context/lib/ui.md §4.
    pub(crate) ui_focus_rects: Option<postretro_ui::tree::FocusRectList>,

    /// Pointer-vs-focus interaction mode (hover moves focus only in `Pointer`).
    /// See: context/lib/input.md §7.
    pub(crate) ui_input_mode: input::InputMode,

    /// Gameplay-UI modal stack + named-tree registry. Built-in trees register at
    /// build. See: context/lib/ui.md §1.
    pub(crate) modal_stack: postretro_ui::modal_stack::ModalStack,

    /// CPU font database + shaper for gameplay UI layout and glyphon text
    /// preparation. Built with the engine default UI faces when the session
    /// exists; boot splash remains font-free.
    pub(crate) font_system: postretro_ui::text::FontSystem,

    /// Script runtime, script context, registries, and every session-lifetime
    /// system that captures a `ScriptCtx` clone.
    pub(crate) scripting: ScriptingCore,

    /// Presentation-cell store for `ui.createLocalState()`. Presentation-only —
    /// NEVER the authoritative store. See: context/lib/ui.md §3/§6.
    pub(crate) presentation_cells: scripting_systems::presentation_cells::PresentationCellStore,

    /// App-side transient presentation lifetime owner. It drains the registry
    /// intake during Render and emits CPU draw data; renderer state stays out of
    /// this session-owned bridge.
    pub(crate) presentation_pool: crate::presentation_pool::PresentationPool,

    /// Latest shared roster and synchronized expiry ordering, independent of
    /// the local draw pool so delayed baselines can still project live bars.
    pub(crate) client_overlay_facts: crate::netcode::ClientOverlayFactState,
    /// One bounded host-selected roster for every participating screen.
    /// Selection and lifetime stay independent of local rendering.
    pub(crate) host_overlay_fact_tracker: crate::netcode::HostOverlayFactTracker,

    /// Gates the one-time restore and every save point.
    pub(crate) state_store_lifecycle: StateStoreLifecycle,

    /// Connected-client cadence for private per-owner state. It advances only
    /// while the transport reports an active participation generation.
    pub(crate) per_owner_save_timer: PerOwnerSaveTimer,

    /// Boot-loaded state retained for per-owner saves and join-seed assembly.
    /// The document remains main-thread-only with the rest of the session.
    pub(crate) persisted_state: Option<PersistedState>,

    /// The mod's character, world and run save slots.
    pub(crate) saves: saves::SaveSlots,

    /// A `--connect` boot's host address and password: the boot connects
    /// before the mod's saves load, so once they do the connection is redone
    /// with the selected character's claim.
    pub(crate) boot_connect: Option<(std::net::SocketAddr, String)>,
    /// A boot flag entered a role this boot has not yet reconciled with the
    /// loaded saves.
    pub(crate) boot_role_pending: bool,

    /// Per-tag kill-count subscriptions. See: context/lib/scripting.md §2.
    pub(crate) progress_tracker: ProgressTracker,

    /// Kill-progress events produced by frame-end deferred removals. They seed
    /// the next frame's game-logic death-event drain so render never runs game
    /// reactions after removal. Level unload clears the carryover before a new
    /// level can install.
    pub(crate) pending_death_events: Vec<String>,

    /// State-crossing watchers (M13 HUD dynamics). See: context/lib/scripting.md §10.4.
    pub(crate) crossing_detector: CrossingDetector,

    /// Maps `classname` strings to engine spawn handlers. Survives level unload.
    /// See: context/lib/scripting.md.
    pub(crate) classname_dispatch: ClassnameDispatch,

    /// Repacks `GpuLight` bytes when any `LightComponent` is dirty.
    /// See: context/lib/scripting.md.
    pub(crate) light_bridge: scripting_systems::light_bridge::LightBridge,

    /// Per-level fog-volume registry side-table; packs `FogVolume` GPU bytes.
    /// See: context/lib/rendering_pipeline.md §7.5.
    pub(crate) fog_volume_bridge: scripting_systems::fog_volume_bridge::FogVolumeBridge,
    /// Per-level emissive-volume entities and the forward shader's volume
    /// table. See: context/lib/rendering_pipeline.md §7.3.
    pub(crate) emissive_volume_bridge:
        scripting_systems::emissive_volume_bridge::EmissiveVolumeBridge,
    pub(crate) trigger_volume_bridge: scripting_systems::trigger_volume_bridge::TriggerVolumeBridge,
    /// Per-level rising-overlap state for host-authoritative trigger evaluation.
    pub(crate) trigger_system: crate::trigger_system::TriggerSystem,
    /// Per-level rising-overlap and prompt state for host-authoritative item touch.
    pub(crate) touch_system: crate::sim::touch::TouchSystem,
    /// Host assist state: the bound `assistable` pair table, rebound with
    /// player events. Session-owned, beside `touch_system`; a surface
    /// teardown leaves it, so a suspended world stays live.
    pub(crate) assist_state: crate::sim::assist::AssistState,

    /// Walks every `BillboardEmitterComponent` after game logic and before
    /// particle sim. See: context/lib/scripting.md.
    pub(crate) emitter_bridge: scripting_systems::emitter_bridge::EmitterBridge,
    pub(crate) particle_pool: postretro_sim::particle_pool::ParticlePool,
    pub(crate) impact_particle_requests: Vec<postretro_foundation::ImpactParticleRequest>,

    /// Packs `SpriteInstance` bytes per collection in the Render stage; never
    /// touches wgpu directly. See: context/lib/scripting.md.
    pub(crate) particle_render: scripting_systems::particle_render::ParticleRenderCollector,

    /// Packs per-instance skinned-mesh world matrices in the Render stage; never
    /// touches wgpu. See: context/lib/scripting.md.
    pub(crate) mesh_render: scripting_systems::mesh_render::MeshRenderCollector,
    /// The poses interrupted fades blend out of. The draw collectors fill it and
    /// place mounts by it; the renderer reads it for the same frame. Cleared on
    /// level unload.
    pub(crate) fade_poses: postretro_model::fade_store::FadePoseStore,
    pub(crate) model_glow: crate::model_glow::ModelGlow,
    /// What every player's weapon plays on their drawn body, and the local one's in the
    /// first-person view with the arms that hold it: the clips they resolve to here, the
    /// events those pass, and on a client the host's reload of its own weapon. Cleared
    /// on level unload.
    pub(crate) weapon_actions: crate::weapon_actions::WeaponActions,

    /// Game-side per-model animation clip tables (name → glTF index + per-index
    /// duration). Cleared on level unload. See: context/lib/scripting.md §10.3.
    pub(crate) mesh_clip_tables: scripting_systems::mesh_anim::MeshClipTables,

    /// Game-side skeletal hit-zone store: per model TYPE, the CPU skeleton,
    /// clips, authored joint-zone table, and a derived broad-phase bound.
    /// CPU-only — no wgpu. See: context/lib/entity_model.md §7.
    pub(crate) hit_zone_store: scripting_systems::hit_zones::HitZoneStore,

    /// Each loaded level's streaming state, and the read issuer and decode
    /// pool every level streams through. Its threads start on first need and
    /// stop only as this session drops, which joins them; no frame waits on
    /// them.
    pub(crate) streaming: SessionStreaming,

    // --- Remaining session state: player options, settings path, frontend
    // declaration, net endpoint, audio subsystem, and (dev-tools) debug-UI. ---
    /// Per-human runtime preferences loaded at build. Seeds input look
    /// preferences; `crouch_mode` is read each input tick by
    /// `resolve_crouch_intent`; `view_feel_scale` feeds `view_feel::evaluate`.
    /// Owned (not `Option`) — defaults stand in when no settings file exists.
    /// See: context/lib/player_options.md
    pub(crate) player_options: options::PlayerOptions,

    /// Generation-aware working-copy bridge for the writable `options.*`
    /// slots. Session ownership preserves pending debounce state across level
    /// unloads and renderer suspend/resume.
    pub(crate) options_bridge: options::OptionsBridge,

    /// OS accessibility preferences (reduced motion, contrast, Windows text
    /// scale), polled at the top of every frame. Subscribed here, on the main
    /// thread, after the first splash frame has presented.
    pub(crate) os_preferences: crate::os_preferences::OsPreferenceFeed,

    /// Resolved `settings.toml` path. Inner `Option` is genuine runtime absence:
    /// `None` when the platform exposes no config directory (the engine then runs
    /// on in-memory defaults without persistence). `OptionsBridge` uses this path
    /// for debounced, options-close, and clean-exit saves.
    /// See: context/lib/player_options.md
    pub(crate) settings_path: Option<PathBuf>,

    /// Per-user data directory each mod's save files live under
    /// (`<data_dir>/<mod_id>/`; `state.json` there is only a migration source),
    /// resolved with `settings_path` from the one app name at boot stage 1.
    /// Per-owner rows key by the selected character's claim. `None` when the
    /// platform exposes no data directory; persistence is then disabled for the
    /// run.
    /// See: context/lib/build_pipeline.md §Distribution packaging
    pub(crate) data_dir: Option<PathBuf>,

    /// Currently committed mod frontend declaration. Successful staged mod-init
    /// commits replace this snapshot. Inner `Option` is genuine runtime absence:
    /// `None` falls back to the engine/default frontend behavior.
    /// See: context/lib/boot_sequence.md §4.
    pub(crate) frontend: Option<Frontend>,

    /// Whether the mod's UI trees offer accessibility, re-evaluated when the
    /// tree set changes so its load-time warning fires once per state.
    /// See: context/lib/ui.md §4.1.
    pub(crate) accessibility_entry_check: crate::app::accessibility_panel::AccessibilityEntryCheck,

    /// Network endpoint (M15 Phase 1). Inner `Option` is genuine runtime absence:
    /// `None` for single-player (net inert); `Host`/`Client` once a
    /// `--host`/`--connect` role's transport is constructed. A malformed net flag
    /// or a failed transport construction degrades to single-player rather than
    /// blocking boot. A client's leave and a host's end also reset it to
    /// `None`: a role moves one way, to single-player. The net subsystem never
    /// touches the registry —
    /// `postretro-netcode` owns that seam. See: context/lib/networking.md.
    pub(crate) net_endpoint: Option<netcode::NetEndpoint>,
    /// An ended host's transport, kept only to deliver each slot's closing
    /// cause: pumped every frame until every slot acknowledges or the close
    /// window passes, then dropped. It admits no one and sends nothing new.
    /// The session is already single-player while it lives.
    pub(crate) closing_host_transport: Option<Box<postretro_net::transport::NetServer>>,

    /// Durable local/listen-host player seats. Connected clients intentionally
    /// own no table: the host is the authority that mints session identities.
    pub(crate) seat_table: Option<netcode::SeatTable>,

    /// Session player status and counts; see `players`.
    pub(crate) session_players: players::SessionPlayers,

    /// Which `occupancy` families exist; see `occupancy_families`.
    pub(crate) occupancy_families: occupancy_families::OccupancyFamilies,

    /// Audio subsystem. Inner `Option` is genuine runtime absence: `None` if kira
    /// init fails — the game then runs silent, never a crash.
    /// See: context/lib/audio.md §1.
    pub(crate) audio: Option<postretro_audio::Audio>,

    /// CPU-side egui debug-UI state (dev-tools only). Inner `Option` is a genuine
    /// runtime/lazy state, NOT "session not yet installed": the constructor needs
    /// the boot-ready renderer's `max_texture_dimension_2d` limit and the window,
    /// neither available at `Session::build` time, so it is lazy-initialized by
    /// `App::ensure_debug_ui` after install and reset to `None` on suspend (the
    /// window-derived state is rebuilt on resume). The GPU half lives on
    /// `Renderer` as `debug_ui_gpu`. See: context/lib/boot_sequence.md §1, §5.
    #[cfg(feature = "dev-tools")]
    pub(crate) debug_ui: Option<render::debug_ui::DebugUi>,
}

/// The focus-engine key of a pushed modal instance.
pub(crate) fn modal_focus_key(
    name: &str,
    instance: postretro_ui::modal_stack::ModalInstance,
) -> String {
    format!("{name}#{}", instance.id())
}

impl Session {
    /// The id and name this player saves under and joins with: the selected
    /// character's. Before saves load, and with no data directory, the
    /// device's player id stands in as the claim, with an empty name.
    pub(crate) fn character_claim(&self) -> (Option<[u8; 16]>, String) {
        if self.saves.is_loaded() {
            (
                self.saves.selected_character_id(),
                self.saves.selected_character_name().to_owned(),
            )
        } else {
            (self.player_options.player_id, String::new())
        }
    }

    /// The focus-engine key and registry name of the tree on top: a pushed
    /// modal is keyed by name and instance, so a fresh push never inherits the
    /// focus a previous instance of the same tree had; with no modal, the
    /// fallback tree (HUD or frontend root) is keyed by name.
    pub(crate) fn ui_focus_target(&self, fallback: &str) -> (String, String) {
        match (
            self.modal_stack.active_name(),
            self.modal_stack.active_instance(),
        ) {
            (Some(name), Some(instance)) => (modal_focus_key(name, instance), name.to_string()),
            _ => (fallback.to_string(), fallback.to_string()),
        }
    }

    /// Drop saved focus for modal instances no longer on the stack, once
    /// enough have accumulated to matter; a settled frame does no work.
    pub(crate) fn prune_ui_focus(&mut self) {
        if self.ui_focus.tree_count() <= self.modal_stack.len() + 8 {
            return;
        }
        let stack = &self.modal_stack;
        self.ui_focus
            .retain_trees(|key| match key.rsplit_once('#') {
                Some((_, id)) => id.parse().is_ok_and(|id| stack.contains_instance_id(id)),
                None => true,
            });
    }

    /// Which UI commands are live under the top of the modal stack.
    pub(crate) fn ui_nav_context(&self) -> input::UiNavContext {
        if self.modal_stack.active_text_entry_target().is_some() {
            input::UiNavContext::TextEntry
        } else if self.ui_dispatch.mode() == input::UiCaptureMode::Capture {
            input::UiNavContext::Capture
        } else {
            input::UiNavContext::Open
        }
    }
}

/// Scripting tranche grouped under [`Session`]. The whole group is built at
/// `Session::build`: `ScriptCtx` is `Clone` (`Rc`-backed), and all clones are
/// distributed from that single construction site.
pub(crate) struct ScriptingCore {
    /// Per-level warning deduplication shared by mover and trigger command
    /// routes. Registries retain clones across reloads; level unload clears it.
    pub(crate) command_diagnostics: crate::mover_commands::MoverCommandDiagnostics,

    /// Host-only auto-close countdowns. This side table intentionally does not
    /// participate in snapshots, digests, or the connected-client simulation.
    pub(crate) auto_close_timers: crate::kinematic_mover::MoverAutoCloseTimers,

    /// Committed mod-wide auto-close default applied when the next level's
    /// static mover components are seeded.
    pub(crate) mover_auto_close_ms: f32,

    /// Weapon sound keys by canonical name, built at level install and rebuilt
    /// on each committed hot reload (`audio.md` §4).
    pub(crate) descriptor_sounds: crate::sound_events::DescriptorSoundTable,

    /// Per-level resolved enemy descriptors and nav-agent bake for the
    /// VM-free fixed-tick spawner executor.
    pub(crate) spawn_context: crate::spawner::SpawnContext,

    /// The script VM runtime. Constructed once here (post-first-pixel); never
    /// recreated. See: context/lib/scripting.md.
    pub(crate) script_runtime: ScriptRuntime,

    /// Holds the entity registry shared by the light bridge and the script
    /// runtime. Outlives the renderer so device resets preserve scripted light
    /// state. See: context/lib/scripting.md.
    pub(crate) script_ctx: ScriptCtx,

    /// Runtime-owned descriptor registry and bind-once evaluator for the
    /// impact policy surface.
    pub(crate) impact_policy_runtime: ImpactPolicyRuntime,

    /// Consulted by `fire_named_event_with_sequences` for `Sequence` steps.
    /// See: context/lib/scripting.md §2.
    pub(crate) sequence_registry: SequencedPrimitiveRegistry,

    /// Resolved by name when a `Primitive` reaction fires.
    /// See: context/lib/scripting.md §2.
    pub(crate) reaction_registry: ReactionPrimitiveRegistry,

    /// Resolved by name when a `Primitive` reaction with no `tag` fires — the
    /// system-reaction arm. See: context/lib/scripting.md §10.4.
    pub(crate) system_registry: SystemReactionRegistry,

    /// Install-time `StoreScope` bindings for system-targeted inline `setState`
    /// IR. Descriptors and queued commands retain raw JSON at the entities
    /// boundary; this binary-side table owns scope-specialized programs and
    /// known rejected command identities for the active reaction set.
    /// Shared with the system queue's dispatch-time `setState` sink.
    pub(crate) system_reaction_ir_bindings: std::rc::Rc<
        std::cell::RefCell<scripting_systems::system_reactions::SystemReactionIrBindings>,
    >,

    /// Install-time bindings for script-authored numeric slot accumulators.
    pub(crate) slot_accumulator_bindings:
        scripting_systems::slot_accumulators::SlotAccumulatorBindings,

    /// Per-session scheduler for `wait` tails (E18; `scripting.md` §12, Steps
    /// after a `wait`). Sibling to the slot accumulators and `auto_close_timers`;
    /// its `Rc<RefCell<_>>` clone is captured into the `wait` control handler at
    /// registration. The host and single player land every step; a connected
    /// client parks every-machine tails and lands only machine-local steps
    /// (`SchedulerRole`). Out of snapshots and digests.
    pub(crate) scheduler: scripting_systems::reaction_scheduler::ReactionScheduler,

    /// Publishes live pawn health before each impact snapshot, then republishes
    /// health, ammo, and reload state for HUD consumers after game logic.
    /// See: context/lib/scripting.md §5 for the store contract.
    pub(crate) player_hud_state: scripting_systems::ui_proxy::PlayerHudStatePublisher,

    /// App-side flash-decay state for the engine-owned `screen.flash` surface.
    /// See: context/lib/ui.md §3.
    pub(crate) flash_decay: scripting_systems::flash_decay::FlashDecay,

    /// App-side vignette-decay state for the engine-owned `screen.vignette`
    /// surface. See: context/lib/ui.md §3.
    pub(crate) vignette_decay: scripting_systems::vignette_decay::VignetteDecay,

    /// App-side screen-shake state for the engine-owned `screen.shake` surface.
    /// See: context/lib/ui.md §3.
    pub(crate) shake_decay: scripting_systems::shake_decay::ShakeDecay,

    /// App-side input-mode tracker: observes mode signals, debounces them, writes
    /// the engine-owned `input.mode` slot, drives `ui_input_mode`.
    /// See: context/lib/input.md §7.
    pub(crate) input_mode_tracker: scripting_systems::input_mode::InputModeTracker,

    /// `(firing source, verb)` pairs this machine already warned about when
    /// its role refused a level, membership or navigation verb. A role change
    /// clears it with the role's other derived state. See:
    /// context/lib/scripting.md §10.4.
    pub(crate) refused_verb_warnings: std::collections::HashSet<(String, &'static str)>,
}

/// Publish owner-local health and evaluate the damage call's pending impact in
/// one fixed-tick seam. The caller already owns the live registry, so the health
/// producer must read that borrow rather than re-enter `ScriptCtx::registry`.
pub(crate) fn evaluate_pending_in_tick_impacts(
    player_hud_state: &mut scripting_systems::ui_proxy::PlayerHudStatePublisher,
    impact_policy_runtime: &mut ImpactPolicyRuntime,
    registry: &mut postretro_entities::EntityRegistry,
) {
    player_hud_state.publish_health_from_registry(registry);
    impact_policy_runtime.evaluate_pending_in_registry(registry);
}

impl Session {
    /// Rebuild the weapon sound table from the live descriptors and warn once
    /// per unknown sound key named anywhere. Runs when a level installs (after
    /// its sounds load) and on each committed hot reload.
    pub(crate) fn refresh_descriptor_sounds(&mut self) {
        let script_ctx = &self.scripting.script_ctx;
        self.scripting.descriptor_sounds = crate::sound_events::DescriptorSoundTable::build(
            &script_ctx.data_registry.borrow().entities,
        );
        if let Some(audio) = self.audio.as_ref() {
            crate::sound_events::warn_unknown_sound_keys(script_ctx, |key| audio.has_sound(key));
        }
    }

    /// Resolve every weapon's view clips and the body clips every player class starts
    /// with, warning once a level about each one its models cannot play, and about what
    /// each class's first-person arms lack. Runs beside
    /// [`refresh_descriptor_sounds`](Self::refresh_descriptor_sounds), after the
    /// level's models are bound.
    pub(crate) fn check_weapon_clips(&mut self) {
        self.weapon_actions.check_loadouts(
            &self.scripting.script_ctx.data_registry.borrow(),
            &self.hit_zone_store,
        );
    }

    /// Build ALL session-lifetime state AFTER the first visible frame,
    /// synchronously and whole-or-nothing. Runs entirely within the single
    /// install redraw — no `await`, no yield. This is the sole session
    /// construction site; all `ScriptCtx` clones are distributed here. It
    /// builds, in boot-order:
    /// 1. finish preloaded player options (identity + first-run write), seeding input;
    /// 2. the fault-tolerant audio subsystem (silent on kira failure);
    /// 3. the scripting bootstrap (`ScriptCtx::new` / `register_all` /
    ///    `ScriptRuntime::new`), the Rust-side registries,
    ///    all `ScriptCtx`-clone consumers, and the input/UI/modal group;
    /// 4. the net endpoint (parse net args, build transport, degrade to
    ///    single-player on failure).
    ///
    /// `frontend` starts `None` (mod-init commits it later this frame) and
    /// `debug_ui` starts `None` (lazy-initialized by `App::ensure_debug_ui` once
    /// the renderer/window are available — see its field doc).
    ///
    /// `boot_timings` is threaded in so the deferred-session marks
    /// (`audio_init_complete`, `script_runtime_ctor`, `net_endpoint_complete`)
    /// record where the work now runs (post-first-pixel). `audio_init_complete`
    /// precedes `script_runtime_ctor`, mirroring the prior boot order.
    ///
    /// The only fallible step is the script-runtime construction (a hard boot
    /// failure); audio, net, and the built-in UI tree disk loads all degrade in
    /// place. `Session::build` returns `Err` on a runtime-construction failure;
    /// the install path stores it in `exit_result` and exits boot.
    /// See: context/lib/boot_sequence.md §1.
    pub(crate) fn build(
        raw_args: &[String],
        core_root: &postretro_ui::CoreRoot,
        app_dirs: &crate::startup::app_dirs::AppDirs,
        boot_options: options::boot::BootOptions,
        boot_timings: &mut StartupTimings,
    ) -> Result<Self> {
        // The document was read before window creation. Identity and first-run
        // writes stay here, after the splash has presented.
        let (player_options, settings_path) = boot_options.finish();

        // 2. Audio: fault-tolerant. A kira/device failure logs and runs silent
        //    (`audio` stays `None`) — never a crash. `audio_init_complete` is
        //    recorded before the scripting bootstrap so the boot order keeps
        //    audio ahead of `script_runtime_ctor`. See: context/lib/audio.md §1.
        let audio = match postretro_audio::Audio::new() {
            Ok(audio) => {
                log::info!("[Audio] Initialized");
                Some(audio)
            }
            Err(err) => {
                log::error!("[Audio] Init failed, running silent: {err}");
                None
            }
        };
        boot_timings.record("audio_init_complete");

        // 3. Scripting bootstrap: primitive registry, runtime construction, SDK
        //    type emission, the Rust-side registries, classname dispatch, and
        //    every `ScriptCtx`-clone subsystem. Extracted into
        //    `build_scripting_core` and shared verbatim with the headless
        //    observability path so the two paths cannot drift. Runs behind first
        //    pixels; records `script_runtime_ctor`. See: context/lib/scripting.md.
        let (mut scripting, classname_dispatch) = build_scripting_core(boot_timings)?;

        let mut input_system = input::InputSystem::new(input::default_bindings());
        input_system.set_mouse_sensitivity(player_options.mouse_sensitivity);
        input_system.set_invert_y(player_options.invert_y);
        input_system.set_scroll_notch_pixels(player_options.scroll_notch_pixels);
        input_system.set_gamepad_look_sensitivity(player_options.gamepad_look_sensitivity);
        input_system.set_gamepad_look_dead_zone(player_options.gamepad_look_dead_zone);
        input_system.set_gamepad_invert_y(player_options.gamepad_invert_y);
        input_system.set_hold_timing_scale(player_options.accessibility.hold_timing_scale);
        let mut bindings = input::BindingState::default();
        bindings.set_swap_confirm_cancel(player_options.swap_confirm_cancel);

        // Register engine built-in trees through the one shared load-and-register
        // path (`tree_asset::register_tree_from_disk`): each built-in screen's
        // `AnchoredTree` is authored in `<core root>/ui/<file>.json` and loaded
        // from disk so a layout edit + reload changes it with no Rust change. A
        // missing/malformed asset warns once and skips the registration — that
        // screen is unavailable, the engine still runs. `core_root` comes from
        // `--core-root`, resolved once at boot; absent, it is `core/` under the
        // working directory, unchanged.
        //
        // The HUD registers under `HUD_NAME` and resolves as the always-on bottom
        // passthrough layer each frame. The pause menu, frontend menu,
        // keyboard, and accessibility panel register as pushed-only modals.
        let mut modal_stack = postretro_ui::modal_stack::ModalStack::new();
        {
            let registry = modal_stack.registry_mut();
            postretro_ui::tree_asset::register_tree_from_disk(
                registry,
                core_root,
                postretro_ui::tree_asset::HUD_NAME,
                "hud.json",
                true,
            );
            postretro_ui::tree_asset::register_tree_from_disk(
                registry,
                core_root,
                postretro_ui::demo::PAUSE_MENU_NAME,
                "pauseMenu.json",
                false,
            );
            postretro_ui::tree_asset::register_tree_from_disk(
                registry,
                core_root,
                postretro_ui::demo::FRONTEND_MENU_NAME,
                "frontendMenu.json",
                false,
            );
            postretro_ui::tree_asset::register_tree_from_disk(
                registry,
                core_root,
                postretro_ui::keyboard_asset::KEYBOARD_TREE_NAME,
                "keyboard.json",
                false,
            );
            postretro_ui::tree_asset::register_tree_from_disk(
                registry,
                core_root,
                postretro_ui::demo::DISPLAY_MODE_CONFIRM_NAME,
                "displayModeConfirm.json",
                false,
            );
            // The engine accessibility panel: reserved name, never shadowed.
            postretro_ui::tree_asset::register_tree_from_disk(
                registry,
                core_root,
                postretro_ui::demo::ACCESSIBILITY_PANEL_NAME,
                "accessibilityPanel.json",
                false,
            );
            // The controls panel's shell; the engine fills its rows.
            postretro_ui::tree_asset::register_tree_from_disk(
                registry,
                core_root,
                postretro_ui::demo::CONTROLS_PANEL_NAME,
                "controlsPanel.json",
                false,
            );
            // The fallback loading screen; a mod tree of the same name, or a
            // mod or catalog loading pool, replaces it.
            postretro_ui::tree_asset::register_tree_from_disk(
                registry,
                core_root,
                crate::startup::loading_screen::LOADING_SCREEN_NAME,
                "loadingScreen.json",
                false,
            );
        }

        // 4. Net endpoint (M15 Phase 1, default single-player). A malformed flag
        //    or a failed transport construction degrades to single-player (net
        //    inert) rather than blocking boot — the engine is playable without
        //    networking. The net subsystem never touches the registry.
        //    See: context/lib/networking.md.
        let parsed = netcode::parse_net_config(raw_args);
        let net_role = match &parsed {
            Ok(config) => config.role.clone(),
            Err(err) => {
                log::error!("[Net] CLI parse failed ({err}); starting single-player");
                netcode::NetRole::SinglePlayer
            }
        };
        // Every role-bound value derives in one place, which in-app entry, a
        // client's leave and a host's end reuse.
        let mut seat_table = None;
        let cli_password = parsed
            .as_ref()
            .ok()
            .and_then(|config| config.password.as_deref());
        let entry = net_entry::enter_role(
            &net_role,
            player_options.player_id.map(|id| (id, "")),
            &mut scripting,
            &mut seat_table,
            getrandom::fill,
            netcode::probe_lan_address,
            cli_password.unwrap_or_default(),
        );
        // Boot publishes the session facts in-app entry publishes.
        net_entry::publish_boot_facts(
            &scripting.script_ctx,
            parsed.as_ref().err(),
            &net_role,
            &entry,
            player_options.last_join_address.as_deref(),
            cli_password,
        );
        let net_endpoint = entry.endpoint;
        let boot_connect = match &net_role {
            netcode::NetRole::Connect { addr } if net_endpoint.is_some() => {
                Some((*addr, cli_password.unwrap_or_default().to_owned()))
            }
            _ => None,
        };
        let trigger_auto_close_timers = scripting.auto_close_timers.clone();
        let trigger_spawn_context = scripting.spawn_context.clone();
        boot_timings.record("net_endpoint_complete");

        // Seed every accessibility working copy and `accessibility.*` slot once,
        // so a mod menu under any tree name shows resolved values from the
        // first frame.
        let mut options_bridge = options::OptionsBridge::new();
        let os_preferences = crate::os_preferences::OsPreferenceFeed::start();
        boot_timings.record("os_reader_started");
        let resolved = options_bridge.seed_accessibility(
            &mut scripting.script_ctx.slot_table.borrow_mut(),
            &player_options,
        );
        let mut audio = audio;
        if let Some(audio) = audio.as_mut() {
            options::apply_to_audio(&resolved, audio);
        }

        Ok(Self {
            input_system,
            bindings,
            glyph_art: Default::default(),
            mod_ui_images: Default::default(),
            loading_screen: crate::startup::loading_screen::LoadingScreenState::new(
                core_root,
                crate::startup::loading_screen::draws_developer_bar(),
            ),
            device_family: Default::default(),
            controls: Default::default(),
            pending_slider_writes: Vec::new(),
            gameplay_input_latch: input::GameplayInputLatch::new(),
            ui_dispatch: input::UiDispatch::new(),
            gamepad_system: input::gamepad::GamepadSystem::new(),
            input_focus: input::InputFocus::Gameplay,
            ui_focus: input::UiFocusEngine::new(),
            ui_focus_rects: None,
            ui_input_mode: input::InputMode::default(),
            modal_stack,
            font_system: postretro_ui::text::build_font_system(),
            scripting,
            presentation_cells: scripting_systems::presentation_cells::PresentationCellStore::new(),
            presentation_pool: crate::presentation_pool::PresentationPool::default(),
            client_overlay_facts: crate::netcode::ClientOverlayFactState::default(),
            host_overlay_fact_tracker: crate::netcode::HostOverlayFactTracker::default(),
            state_store_lifecycle: StateStoreLifecycle::default(),
            per_owner_save_timer: PerOwnerSaveTimer::default(),
            persisted_state: None,
            saves: saves::SaveSlots::default(),
            boot_role_pending: net_endpoint.is_some(),
            boot_connect,
            progress_tracker: ProgressTracker::new(),
            pending_death_events: Vec::new(),
            crossing_detector: CrossingDetector::new(),
            classname_dispatch,
            light_bridge: scripting_systems::light_bridge::LightBridge::new(),
            fog_volume_bridge: scripting_systems::fog_volume_bridge::FogVolumeBridge::new(),
            emissive_volume_bridge:
                scripting_systems::emissive_volume_bridge::EmissiveVolumeBridge::new(),
            trigger_volume_bridge:
                scripting_systems::trigger_volume_bridge::TriggerVolumeBridge::new(),
            trigger_system: crate::trigger_system::TriggerSystem::with_mover_auto_close_timers(
                trigger_auto_close_timers,
            )
            .with_spawn_context(trigger_spawn_context),
            touch_system: crate::sim::touch::TouchSystem::default(),
            assist_state: crate::sim::assist::AssistState::default(),
            emitter_bridge: scripting_systems::emitter_bridge::EmitterBridge::new(),
            particle_pool: postretro_sim::particle_pool::ParticlePool::new(),
            impact_particle_requests: Vec::new(),
            particle_render: scripting_systems::particle_render::ParticleRenderCollector::new(),
            mesh_render: scripting_systems::mesh_render::MeshRenderCollector::new(),
            fade_poses: Default::default(),
            weapon_actions: Default::default(),
            model_glow: crate::model_glow::ModelGlow::default(),
            mesh_clip_tables: scripting_systems::mesh_anim::MeshClipTables::new(),
            hit_zone_store: scripting_systems::hit_zones::HitZoneStore::new(),
            streaming: SessionStreaming::at_launch(),
            player_options,
            options_bridge,
            os_preferences,
            settings_path,
            data_dir: app_dirs.data_dir().map(Path::to_path_buf),
            // Committed by mod-init later this same install frame; engine/default
            // frontend until then.
            frontend: None,
            accessibility_entry_check: Default::default(),
            net_endpoint,
            closing_host_transport: None,
            seat_table,
            session_players: Default::default(),
            occupancy_families: Default::default(),
            audio,
            // Lazy: built by `App::ensure_debug_ui` once the renderer/window are
            // available, reset on suspend. See the field doc.
            #[cfg(feature = "dev-tools")]
            debug_ui: None,
        })
    }
}

/// Test helper that completes a boot-options preload, including identity and
/// persistence behavior. Production consumes the preloaded owner after the
/// first present; pure `PlayerOptions::load` remains deterministic.
#[cfg(test)]
fn load_player_options(settings_path: Option<&Path>) -> options::PlayerOptions {
    options::boot::BootOptions::load(settings_path.map(Path::to_path_buf))
        .finish()
        .0
}

/// Construct the scripting core — the script VM runtime, script context, all
/// Rust-side registries (sequence/reaction/system), the classname dispatch table,
/// and every subsystem that captures a `ScriptCtx` clone — shared verbatim
/// between [`Session::build`] (windowed) and the headless observability path so
/// the two cannot drift. Returns the assembled [`ScriptingCore`] and the separate
/// [`ClassnameDispatch`] field (dispatch is not part of `ScriptingCore`). The
/// screen-effect decay fields on `ScriptingCore` are built here too and sit unused
/// on the headless path.
///
/// Records `script_runtime_ctor` into `timings` at the exact point
/// `Session::build` has always recorded it (right after runtime construction), so
/// the boot-order marks are unchanged. The only fallible step is script-runtime
/// construction. See: context/lib/boot_sequence.md §1, context/lib/scripting.md §12.
fn build_scripting_core(
    timings: &mut StartupTimings,
) -> Result<(ScriptingCore, ClassnameDispatch)> {
    let script_ctx = ScriptCtx::new();
    let command_diagnostics = crate::mover_commands::MoverCommandDiagnostics::default();
    let auto_close_timers = crate::kinematic_mover::MoverAutoCloseTimers::default();
    let spawn_context = crate::spawner::SpawnContext::default();
    let mut script_registry = PrimitiveRegistry::new();
    register_all(&mut script_registry, script_ctx.clone());
    let script_runtime = ScriptRuntime::new(
        &script_registry,
        &ScriptRuntimeConfig::default(),
        &script_ctx,
    )
    .context("failed to construct script runtime")?;
    // The runtime is now constructed behind first pixels; record the mark where it
    // actually fires so the boot order line proves first pixels precede
    // `script_runtime_ctor`. See: context/lib/boot_sequence.md §1.
    timings.record("script_runtime_ctor");

    // Timed-reaction scheduler. Its clone is captured into the `wait`
    // control primitive registered just below.
    let scheduler = scripting_systems::reaction_scheduler::ReactionScheduler::default();

    // Rust-only handlers on the sequence-dispatch path — distinct from the
    // script-facing primitive registry (these never run inside QuickJS/Luau).
    let mut sequence_registry = SequencedPrimitiveRegistry::new();
    scripting_systems::reaction_scheduler::register_reaction_control_primitives(
        &mut sequence_registry,
        scheduler.clone(),
    );
    register_sequenced_light_primitives(&mut sequence_registry, script_ctx.clone());
    register_sequenced_fog_primitives(&mut sequence_registry, script_ctx.clone());
    register_sequenced_emissive_primitives(&mut sequence_registry, script_ctx.clone());
    register_sequenced_mover_primitives(
        &mut sequence_registry,
        script_ctx.clone(),
        command_diagnostics.clone(),
        auto_close_timers.clone(),
    );
    register_sequenced_trigger_primitives(
        &mut sequence_registry,
        script_ctx.clone(),
        command_diagnostics.clone(),
    );
    postretro_sim::life_state_commands::register_sequenced_life_state_primitives(
        &mut sequence_registry,
        script_ctx.clone(),
    );
    postretro_sim::teleporter_commands::register_sequenced_teleporter_primitives(
        &mut sequence_registry,
        script_ctx.clone(),
    );
    postretro_sim::seam_commands::register_sequenced_seam_primitives(
        &mut sequence_registry,
        script_ctx.clone(),
    );
    postretro_sim::respawn_commands::register_sequenced_respawn_primitives(
        &mut sequence_registry,
        script_ctx.clone(),
    );
    postretro_sim::ghost_link_commands::register_sequenced_ghost_link_primitives(
        &mut sequence_registry,
        script_ctx.clone(),
    );
    register_sequenced_spawner_primitives(
        &mut sequence_registry,
        script_ctx.clone(),
        spawn_context.clone(),
    );
    register_sequenced_trap_primitives(&mut sequence_registry, script_ctx.clone());
    postretro_sim::attack_pools::commands::register_sequenced_attack_pool_primitives(
        &mut sequence_registry,
        script_ctx.clone(),
    );

    // Reaction-primitive handlers invoked by name when a `Primitive` reaction
    // fires. Populated once at startup; survives level reloads.
    let mut reaction_registry = ReactionPrimitiveRegistry::new();
    register_emitter_reaction_primitives(&mut reaction_registry);
    register_npc_state_reaction_primitives(&mut reaction_registry);
    register_grant_reactions(&mut reaction_registry);
    postretro_sim::status_commands::register_status_reactions(
        &mut reaction_registry,
        script_ctx.owner_slot_writes_enabled.clone(),
    );
    register_fog_reaction_primitives(&mut reaction_registry);
    register_emissive_reaction_primitives(&mut reaction_registry);
    register_light_reaction_primitives(&mut reaction_registry);
    register_mover_reaction_primitives(
        &mut reaction_registry,
        command_diagnostics.clone(),
        auto_close_timers.clone(),
    );
    register_spawner_reaction_primitives(&mut reaction_registry, spawn_context.clone());
    register_trigger_reaction_primitives(&mut reaction_registry, command_diagnostics.clone());
    postretro_sim::life_state_commands::register_life_state_reaction_primitives(
        &mut reaction_registry,
        script_ctx.clone(),
    );
    postretro_sim::teleporter_commands::register_teleporter_reaction_primitives(
        &mut reaction_registry,
        script_ctx.clone(),
    );
    postretro_sim::seam_commands::register_seam_reaction_primitives(
        &mut reaction_registry,
        script_ctx.clone(),
    );
    postretro_sim::respawn_commands::register_respawn_reaction_primitives(
        &mut reaction_registry,
        script_ctx.clone(),
    );
    postretro_sim::ghost_link_commands::register_ghost_link_reaction_primitives(
        &mut reaction_registry,
        script_ctx.clone(),
    );

    // System-reaction handlers (no entity targets) — the second arm of the shared
    // named-reaction vocabulary. They enqueue typed commands onto
    // `script_ctx.system_commands`. See: context/lib/scripting.md §10.4.
    let mut system_registry = SystemReactionRegistry::new();
    register_system_reaction_primitives(&mut system_registry);

    // Built-in classname dispatch — survives level unload because handlers
    // describe engine types, not per-level state. A separate `Session` field, not
    // inside `ScriptingCore`. See: context/lib/scripting.md.
    let mut classname_dispatch = ClassnameDispatch::new();
    register_builtin_classnames(&mut classname_dispatch);

    // Subsystems that each capture a `ScriptCtx` clone (`Rc`-backed handle). All
    // clones in the script tranche are distributed here.
    let player_hud_state =
        scripting_systems::ui_proxy::PlayerHudStatePublisher::new(script_ctx.clone());
    let flash_decay = scripting_systems::flash_decay::FlashDecay::new(script_ctx.clone());
    let vignette_decay = scripting_systems::vignette_decay::VignetteDecay::new(script_ctx.clone());
    let shake_decay = scripting_systems::shake_decay::ShakeDecay::new(script_ctx.clone());
    let input_mode_tracker =
        scripting_systems::input_mode::InputModeTracker::new(script_ctx.clone());
    // Reactions fired by address write `setState` and text edits at dispatch
    // through this sink, in body order (scripting.md §12, Body order).
    let system_reaction_ir_bindings = std::rc::Rc::new(std::cell::RefCell::new(
        scripting_systems::system_reactions::SystemReactionIrBindings::default(),
    ));
    scripting_systems::system_reactions::SystemStateSink::install(
        &script_ctx,
        system_reaction_ir_bindings.clone(),
    );

    let scripting = ScriptingCore {
        command_diagnostics,
        auto_close_timers,
        mover_auto_close_ms: crate::runtime_movers::ENGINE_AUTO_CLOSE_MS,
        descriptor_sounds: Default::default(),
        spawn_context,
        script_runtime,
        impact_policy_runtime: ImpactPolicyRuntime::new(script_ctx.clone()),
        script_ctx,
        sequence_registry,
        reaction_registry,
        system_registry,
        system_reaction_ir_bindings,
        slot_accumulator_bindings: Default::default(),
        scheduler,
        player_hud_state,
        flash_decay,
        vignette_decay,
        shake_decay,
        input_mode_tracker,
        refused_verb_warnings: Default::default(),
    };
    Ok((scripting, classname_dispatch))
}

impl ScriptingCore {
    pub(crate) fn dispatch_npc_life_state_entries(&self) {
        postretro_sim::npc_lifecycle::dispatch_entries(
            &self.script_ctx,
            &self.sequence_registry,
            &self.reaction_registry,
            &self.system_registry,
        );
    }

    pub(crate) fn dispatch_npc_progress(&self, names: impl IntoIterator<Item = String>) {
        postretro_scripting_core::reaction_dispatch::dispatch_deferred_named_events_with_sequences(
            names.into_iter().map(|name| {
                (
                    name,
                    postretro_entities::FireOrigin::HostOnly(postretro_entities::FireSubject::None),
                )
            }),
            &self.script_ctx.data_registry.borrow(),
            &self.sequence_registry,
            &self.reaction_registry,
            &self.system_registry,
            &self.script_ctx,
        );
    }

    /// Evaluate one damage call's pending impacts against engine state published
    /// from the same post-damage registry borrow.
    pub(crate) fn evaluate_pending_in_tick_impacts(
        &mut self,
        registry: &mut postretro_entities::EntityRegistry,
    ) {
        evaluate_pending_in_tick_impacts(
            &mut self.player_hud_state,
            &mut self.impact_policy_runtime,
            registry,
        );
    }

    /// Frame-end script-impact pass (`scripting.md` §2, Impact-policy
    /// evaluation): the host or single player evaluates script damage that
    /// landed outside a tick, after republishing pawn health; a connected
    /// client discards it unevaluated. Runs before the removal pass.
    pub(crate) fn settle_frame_end_impacts(&mut self, connected_client: bool) {
        if connected_client {
            self.impact_policy_runtime.discard_client_pending();
            return;
        }
        let registry = self.script_ctx.registry.clone();
        self.evaluate_pending_in_tick_impacts(&mut registry.borrow_mut());
    }

    /// Hosted combat streams each original damage edge into the shared bounded
    /// selector while preserving the same post-damage owner HUD publication.
    pub(crate) fn evaluate_pending_in_tick_impacts_with_overlay_sink(
        &mut self,
        registry: &mut postretro_entities::EntityRegistry,
        sink: impl FnMut(
            &postretro_entities::EntityRegistry,
            crate::impact_policy::DamagedEnemyOverlayDamage,
        ),
    ) {
        self.player_hud_state.publish_health_from_registry(registry);
        self.impact_policy_runtime
            .evaluate_pending_in_registry_with_overlay_sink(registry, sink);
    }

    /// Drain the validated mod manifest's engine-global registrations into the
    /// `DataRegistry`: entity-type descriptors, the map catalog, fluids, the optional
    /// default weapon placement, global reactions (validated against the sequence
    /// registry), global crossings, and global trigger pools. Shared by
    /// the windowed splash path and the headless driver so the two cannot drift —
    /// without this drain the archetype sweep sees an empty entity-type list and
    /// no player pawn spawns.
    ///
    /// Scope: the `DataRegistry` surface only. The windowed path additionally
    /// drains the manifest's UI trees, theme, fonts, and frontend after this call
    /// (all UI-lifetime state a headless run has no home for). A `None` manifest
    /// (debug build, no start-script) is a no-op here; the headless driver rejects
    /// that case up front via [`require_headless_mod_manifest`].
    /// See: context/lib/boot_sequence.md §3, context/lib/scripting.md §2.
    pub(crate) fn drain_manifest_registrations(&mut self) {
        let mod_id = self
            .script_runtime
            .committed_mod_identity()
            .map(|(id, _)| id.to_string());
        let (
            events,
            presentation_templates,
            presentation_overlays,
            defense,
            attack_budgets,
            factions,
        ) = {
            let Some(manifest) = self.script_runtime.mod_manifest_mut() else {
                return;
            };
            if let Err(error) = manifest.resolve_entity_faction_indices() {
                // This should be unreachable after the strict manifest parse,
                // but retaining the failed snapshot is safer than committing a
                // descriptor whose named faction could not resolve.
                log::error!(
                    "[Scripting] manifest faction resolution rejected during drain: {error}"
                );
                return;
            }
            // `manifest` borrows `self.script_runtime`; `data_registry` and
            // `sequence_registry` are disjoint fields, so all three coexist.
            let mut data_registry = self.script_ctx.data_registry.borrow_mut();
            let descriptors = std::mem::take(&mut manifest.entities);
            // Source names parallel `entities` only until this one-time drain.
            // Keep the retained manifest internally consistent if a caller
            // probes the drain path again after registrations were consumed.
            manifest.entity_faction_names.clear();
            for desc in descriptors {
                data_registry.upsert_entity_type(desc);
            }
            data_registry.default_npc_life_states = manifest.default_npc_life_states.take();
            data_registry.corpse_budget = manifest.corpse_budget;
            data_registry.npc_events = std::mem::take(&mut manifest.npc_events);
            data_registry.rebuild_life_state_table();
            {
                let mut registry = self.script_ctx.registry.borrow_mut();
                registry.set_default_npc_life_states(data_registry.default_npc_life_states.clone());
                registry.set_mod_corpse_budget(data_registry.corpse_budget);
            }
            data_registry.replace_maps(std::mem::take(&mut manifest.maps));
            data_registry.replace_fluids(std::mem::take(&mut manifest.fluids));
            data_registry.replace_ghost_styles(std::mem::take(&mut manifest.ghost_styles));
            data_registry.set_default_weapon_placement(manifest.default_weapon_placement.take());
            data_registry.set_default_viewmodel_motion(manifest.default_viewmodel_motion.take());
            let global_reactions = validate_scoped_sequence_primitives(
                std::mem::take(&mut manifest.reactions),
                &self.sequence_registry,
            );
            data_registry.replace_global_reactions(global_reactions);
            data_registry.replace_global_crossings(std::mem::take(&mut manifest.crossings));
            data_registry
                .replace_global_trigger_events(std::mem::take(&mut manifest.trigger_events));
            data_registry.replace_global_trigger_pools(std::mem::take(&mut manifest.trigger_pools));
            data_registry.replace_global_player_events(std::mem::take(&mut manifest.player_events));
            (
                std::mem::take(&mut manifest.events),
                std::mem::take(&mut manifest.presentation_templates),
                std::mem::take(&mut manifest.presentation_overlays),
                manifest.defense.clone(),
                manifest.attack_budgets.clone(),
                std::mem::take(&mut manifest.factions),
            )
        };
        postretro_scripting_core::defense_vocabulary::commit_defense_vocabulary(
            &self.script_ctx,
            defense,
        );
        // After the damage vocabulary: friendly-fire rows resolve their
        // `dispatch` types against it (`DataRegistry::replace_factions`).
        self.script_ctx.data_registry.borrow_mut().replace_factions(
            factions,
            &mut self.script_ctx.faction_sentiment.borrow_mut(),
            &mut self.script_ctx.friendly_fire.borrow_mut(),
        );
        postretro_scripting_core::attack_budget_vocabulary::commit_attack_budgets(
            &self.script_ctx,
            attack_budgets,
        );
        postretro_sim::sim::defense_parameters::DefenseParameters::install(&self.script_ctx);
        postretro_sim::sim::weapon_speeds::WeaponSpeeds::install(&self.script_ctx);
        self.impact_policy_runtime.set_mod_id(mod_id);
        self.impact_policy_runtime.replace_global_events(events);
        self.impact_policy_runtime
            .replace_presentation_templates(presentation_templates);
        self.impact_policy_runtime
            .replace_presentation_overlays(presentation_overlays);
    }

    /// Renderer-facing copy of the committed passive template registry. The
    /// policy runtime resolves spawn handles while the renderer independently
    /// owns widget layout, so callers only transfer this VM-free snapshot.
    pub(crate) fn presentation_templates(
        &self,
    ) -> Vec<postretro_scripting_core::data_descriptors::PresentationTemplate> {
        self.impact_policy_runtime.presentation_templates()
    }

    pub(crate) fn presentation_template_registry(
        &self,
    ) -> &std::collections::HashMap<
        String,
        postretro_scripting_core::data_descriptors::PresentationTemplate,
    > {
        self.impact_policy_runtime.presentation_template_registry()
    }
}

// --- Headless observability session construction ---------------------------
//
// A reduced session-construction path beside `Session::build`: the scripting core
// only (script runtime + context, registries, classname dispatch, the data-script
// runner living on the runtime), with no audio, input, UI/modal stack, net
// endpoint, player options completion, or window. The headless driver
// (`observability::driver`) loads a `.prl` map, runs fixed ticks with scripted
// commands, dumps world state, and exits — without a GPU or display server. A net
// endpoint is deliberately omitted, not designed out: Epic 15 Phase 4's dedicated
// server attaches one to this same path later. See:
// context/plans/done/agentic-observability.

/// Remedy for a missing `scripts-build`. Bundle holders read it, so it names
/// what they can check, never a checkout-only command.
#[cfg(all(feature = "observability", debug_assertions))]
const SCRIPTS_BUILD_HINT: &str = "it must sit beside the engine executable, as it does in an SDK \
     bundle's `bin/`";

/// Remedy for a headless run whose mod has no start script. The mod root is the
/// runspec map's grandparent (`<mod>/maps/<name>.prl`).
#[cfg(feature = "observability")]
const START_SCRIPT_HINT: &str = "the runspec's `map` must be `<mod>/maps/<name>.prl`, relative to the \
     working directory, in a mod folder holding `start-script.ts`, `start-script.js` or \
     `start-script.luau`";

/// Reduced session-lifetime container for headless runs: the scripting core and
/// the classname dispatch table, plus the content root derived from the runspec
/// map path. No windowed session-lifetime state (audio, input, UI, net, options).
/// See the module-level comment above.
#[cfg(feature = "observability")]
pub(crate) struct HeadlessSession {
    /// Scripting core shared verbatim with [`Session`]. Mod-init and the
    /// data-script runner live on `scripting.script_runtime`; the manifest drain
    /// is [`ScriptingCore::drain_manifest_registrations`].
    pub(crate) scripting: ScriptingCore,

    /// Built-in classname dispatch table — a separate field, matching `Session`.
    pub(crate) classname_dispatch: ClassnameDispatch,

    /// Content root derived from the runspec map path (windowed derives from
    /// argv). The driver uses it to run mod-init and resolve the map.
    pub(crate) content_root: PathBuf,
}

#[cfg(feature = "observability")]
impl HeadlessSession {
    /// Build the reduced headless session for `map_path`. Debug builds first
    /// require the `scripts-build` sidecar, which compiles the mod's
    /// `start-script.ts`; release builds run the precompiled start script and
    /// never look for it. Derives the content root from the map path via
    /// `content_root_from_map` (the windowed helper), then builds the scripting
    /// core shared with [`Session::build`].
    ///
    /// Mod-init, the `None`-manifest check ([`require_headless_mod_manifest`]), and
    /// the manifest drain ([`ScriptingCore::drain_manifest_registrations`]) are
    /// driver steps performed by `observability::driver`, not part of construction.
    pub(crate) fn build(map_path: &std::path::Path) -> Result<Self> {
        #[cfg(debug_assertions)]
        require_scripts_build_sidecar()?;
        let content_root = crate::startup::session::content_root_from_map(map_path.to_str());
        // Headless has no boot-timing surface; the shared extractor records its
        // `script_runtime_ctor` mark into a throwaway.
        let mut timings = StartupTimings::new();
        let (scripting, classname_dispatch) = build_scripting_core(&mut timings)?;
        Ok(Self {
            scripting,
            classname_dispatch,
            content_root,
        })
    }
}

/// Reject a headless run when the `scripts-build` sidecar is absent. Debug only,
/// like the compiler path it detects: only a debug mod-init compiles
/// `start-script.ts`. Detection touches process env; the pure decision lives in
/// [`require_scripts_build_present`] for unit testing.
#[cfg(all(feature = "observability", debug_assertions))]
fn require_scripts_build_sidecar() -> Result<()> {
    require_scripts_build_present(
        postretro_scripting_core::watcher::TsCompilerPath::detect().is_some(),
    )
}

/// Pure core of [`require_scripts_build_sidecar`]: error naming where the
/// sidecar must sit when it is absent.
#[cfg(all(feature = "observability", debug_assertions))]
fn require_scripts_build_present(present: bool) -> Result<()> {
    if present {
        Ok(())
    } else {
        anyhow::bail!("[Headless] `scripts-build` sidecar not found; {SCRIPTS_BUILD_HINT}");
    }
}

/// Reject a headless run when mod-init produced no manifest. In debug builds
/// `run_mod_init` returns `Ok` with a `None` manifest when no start-script exists,
/// so a driver must call this after mod-init rather than trusting its `Result` — a
/// `None` manifest means the entity-type registry stays empty and no player pawn
/// would spawn. A release mod-init returns the error itself. Pure and
/// unit-testable; the driver passes `runtime.mod_manifest().is_some()`.
#[cfg(feature = "observability")]
pub(crate) fn require_headless_mod_manifest(manifest_present: bool) -> Result<()> {
    if manifest_present {
        Ok(())
    } else {
        anyhow::bail!(
            "[Headless] mod-init produced no manifest (missing start-script); {START_SCRIPT_HINT}"
        );
    }
}

#[cfg(all(test, feature = "observability"))]
mod headless_tests {
    use super::*;

    // Debug only, like the sidecar requirement under test.
    #[cfg(debug_assertions)]
    #[test]
    fn scripts_build_present_is_ok_when_sidecar_found() {
        assert!(require_scripts_build_present(true).is_ok());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn scripts_build_absent_errors_and_names_where_it_belongs() {
        let err = require_scripts_build_present(false).expect_err("absent sidecar must reject");
        let msg = format!("{err}");
        assert!(msg.contains("scripts-build"), "names the sidecar: {msg}");
        assert!(msg.contains("beside the engine"), "names where: {msg}");
        assert!(!msg.contains("xtask"), "bundle-runnable remedy: {msg}");
    }

    #[test]
    fn headless_mod_manifest_is_ok_when_present() {
        assert!(require_headless_mod_manifest(true).is_ok());
    }

    #[test]
    fn headless_mod_manifest_none_errors_and_names_the_mod_layout() {
        let err = require_headless_mod_manifest(false).expect_err("None manifest must reject");
        let msg = format!("{err}");
        assert!(
            msg.contains("manifest"),
            "names the missing manifest: {msg}"
        );
        assert!(msg.contains("start-script"), "names the script: {msg}");
        assert!(!msg.contains("xtask"), "bundle-runnable remedy: {msg}");
    }
}

/// The focus export when it describes the tree named `name`, or `None` while it
/// still describes another tree (the stack changed earlier this frame).
pub(crate) fn focus_rects_for<'a>(
    rects: Option<&'a postretro_ui::tree::FocusRectList>,
    name: &str,
) -> Option<&'a postretro_ui::tree::FocusRectList> {
    rects.filter(|rects| rects.owner.as_ref().is_none_or(|owner| owner.name == name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn session_options_generate_and_persist_missing_device_identity() {
        let dir = tempdir().expect("temporary settings directory");
        let path = dir.path().join("settings.toml");

        let generated = load_player_options(Some(&path));
        let player_id = generated.player_id.expect("session generated player id");
        assert!(path.exists(), "generated identity is persisted");

        let reloaded = options::PlayerOptions::load(&path);
        assert_eq!(reloaded.player_id, Some(player_id));
    }

    #[test]
    fn session_options_persist_identity_added_to_existing_settings() {
        let dir = tempdir().expect("temporary settings directory");
        let path = dir.path().join("settings.toml");
        std::fs::write(&path, "invert_y = true\n").expect("write existing settings");

        let generated = load_player_options(Some(&path));
        assert!(generated.invert_y);
        assert!(generated.player_id.is_some());

        let reloaded = options::PlayerOptions::load(&path);
        assert_eq!(reloaded.player_id, generated.player_id);
    }

    /// Every file under `root`, by path, with its bytes.
    fn snapshot(root: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut files = std::collections::BTreeMap::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).expect("read snapshot directory") {
                let path = entry.expect("snapshot entry").path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    let bytes = std::fs::read(&path).expect("read snapshot file");
                    files.insert(path, bytes);
                }
            }
        }
        files
    }

    /// P1: a game's first launch, with the bare-launch directory already holding
    /// settings and state, starts from defaults and a fresh `player_id` under its
    /// own name — so the accessibility panel shows again — and reads or writes
    /// nothing under `postretro/`.
    #[test]
    fn first_launch_under_a_new_app_name_leaves_the_postretro_directory_untouched() {
        use crate::scripting::state_persistence::{load_persisted_state, state_path};
        use crate::startup::app_dirs::AppDirs;

        let home = tempdir().expect("temporary home directory");
        let bare_root = home.path().join("postretro");
        let bare = AppDirs::at(&bare_root.join("config"), &bare_root.join("data"));
        let game = AppDirs::at(
            &home.path().join("my-game/config"),
            &home.path().join("my-game/data"),
        );

        // An earlier bare launch: customized settings with an identity and a
        // shown panel, plus a mod's saved state.
        let bare_settings = bare.settings_path().expect("bare settings path");
        std::fs::create_dir_all(bare_settings.parent().unwrap()).unwrap();
        std::fs::write(
            &bare_settings,
            "invert_y = true\naccessibility_panel_shown = true\n",
        )
        .unwrap();
        let bare_options = load_player_options(Some(&bare_settings));
        let bare_state = state_path(bare.data_dir(), "dev").expect("bare state path");
        std::fs::create_dir_all(bare_state.parent().unwrap()).unwrap();
        std::fs::write(&bare_state, r#"{"version":4,"slots":{}}"#).unwrap();
        let before = snapshot(&bare_root);

        let game_settings = game.settings_path().expect("game settings path");
        let game_options = load_player_options(Some(&game_settings));
        let game_state = state_path(game.data_dir(), "dev").expect("game state path");

        assert!(game_settings.exists(), "first launch writes defaults");
        assert!(!game_options.invert_y);
        assert!(!game_options.accessibility_panel_shown);
        assert!(game_options.player_id.is_some());
        assert_ne!(game_options.player_id, bare_options.player_id);
        assert_eq!(
            options::PlayerOptions::load(&game_settings).player_id,
            game_options.player_id,
            "the fresh identity is persisted under the new name"
        );
        assert!(
            load_persisted_state(&game_state)
                .expect("an absent state file is not an error")
                .is_none(),
            "restore under the new name finds no state"
        );
        assert_eq!(snapshot(&bare_root), before);
    }

    #[test]
    fn session_options_connect_anonymously_without_persistent_settings() {
        let player_options = load_player_options(None);

        assert_eq!(player_options.player_id, None);
    }

    #[test]
    fn session_options_leave_malformed_settings_anonymous_and_untouched() {
        let dir = tempdir().expect("temporary settings directory");
        let path = dir.path().join("settings.toml");
        let malformed = "this is not valid toml = = =\n";
        std::fs::write(&path, malformed).expect("write malformed settings");

        let player_options = load_player_options(Some(&path));

        assert_eq!(player_options.player_id, None);
        assert_eq!(
            std::fs::read_to_string(&path).expect("read malformed settings"),
            malformed
        );
    }
}
