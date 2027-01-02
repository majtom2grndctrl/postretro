// Session-lifetime boot construction: argument parsing, content-root selection,
// `App` assembly, and the `PendingSessionInit` owner that constructs the entire
// `Session` after the first visible logo frame. `Session::build` is the sole
// session construction site; `App` holds only boot-lifetime fields plus
// `session: Option<Session>`.
// See: context/lib/boot_sequence.md §1 (Boot Order, stages 1-4)

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use glam::Vec3;
use winit::event_loop::EventLoop;

use crate::camera::Camera;
use crate::frame_timing::{FrameRateMeter, FrameTiming, InterpolableState};
use crate::input;
use crate::startup::app_dirs::{APP_NAME_FLAG, AppDirs, validate_app_name};
#[cfg(any(test, feature = "dev-tools"))]
use crate::startup::cli_flags::PLAY_INPUT_REPORT_FLAG;
use crate::startup::cli_flags::{
    BAKED_ROOT_FLAG, CAPTURE_FLAG, CONTENT_ROOT_FLAG, CORE_ROOT_FLAG, FFMPEG_FLAG, HEADLESS_FLAG,
    MOD_FLAG, PLAY_INPUT_FLAG, POOL_SEED_FLAG, WINDOWED_FLAG, equals_value,
};
use crate::startup::{LevelSource, StartupTimings};
use crate::trigger_pools::{TriggerPoolSeedPolicy, entropy_seed};
use crate::{App, collision, kinematic_mover, view_feel};
use postretro_foundation::{ModThemeTokens, SwitchingDescriptor};

/// Dev-default boot map when no content root or map argument is supplied. Used by
/// `content_root_from_map` to derive the default `content/dev` root.
const DEFAULT_MAP_PATH: &str = "content/dev/maps/campaign-test.prl";

/// The one directory every mod lives directly under. `--mod <name>` selects
/// `content/<name>`; the two-component shape is what the runtime's `baked/`
/// grandparent derivation needs (`build_pipeline.md` §Baked texture mips), so
/// fixing the container here is what keeps a mod name from being a path.
const CONTENT_DIR: &str = "content";

/// Built session: the winit event loop plus the constructed `App`, handed back to
/// `main` so it can drive the loop and return the app's exit result.
pub(crate) struct BootSession {
    pub(crate) event_loop: EventLoop<()>,
    pub(crate) app: App,
}

/// Arguments parsed before either entry path branches. The explicit override is
/// retained rather than a precomputed entropy seed so a windowed restart gets a
/// fresh roll while a pinned `--pool-seed` stays reproducible.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct SessionBootConfig {
    pool_seed_override: Option<u64>,
    start_pose: Option<super::start_pose::StartPose>,
}

impl SessionBootConfig {
    fn from_args(args: &[String]) -> Self {
        let pool_seed_override = match pool_seed_arg(args) {
            PoolSeedArg::Absent => None,
            PoolSeedArg::Valid(seed) => Some(seed),
            PoolSeedArg::Invalid(value) => {
                log::warn!(
                    "[TriggerPools] invalid --pool-seed value {value:?}; using the default policy"
                );
                None
            }
        };
        Self {
            pool_seed_override,
            start_pose: super::start_pose::start_pose_arg(args),
        }
    }

    /// A config as `--pool-seed <seed>` would parse it.
    #[cfg(test)]
    pub(crate) fn with_pool_seed(seed: u64) -> Self {
        Self {
            pool_seed_override: Some(seed),
            start_pose: None,
        }
    }

    /// A config as `--start-pose` would parse `pose`.
    #[cfg(test)]
    pub(crate) fn with_start_pose(pose: super::start_pose::StartPose) -> Self {
        Self {
            pool_seed_override: None,
            start_pose: Some(pose),
        }
    }

    /// `--start-pose`, while no install has taken it.
    pub(crate) fn start_pose(&self) -> Option<super::start_pose::StartPose> {
        self.start_pose
    }

    /// `--start-pose` override, handed out once: only the session's first
    /// gameplay install starts there; later installs use their map spawn.
    pub(crate) fn take_start_pose(&mut self) -> Option<super::start_pose::StartPose> {
        self.start_pose.take()
    }

    /// Windowed installs always roll. Without an explicit seed, resolve fresh
    /// entropy at each install so restarting a level is a new run.
    pub(crate) fn windowed_trigger_pool_policy(self) -> TriggerPoolSeedPolicy {
        TriggerPoolSeedPolicy::Seeded(self.pool_seed_override.unwrap_or_else(entropy_seed))
    }

    /// Headless runs deliberately avoid an unpinned random subset, but a pinned
    /// CLI seed restores the same seeded install path used by windowed sessions.
    #[cfg_attr(not(feature = "observability"), allow(dead_code))]
    pub(crate) fn headless_trigger_pool_policy(self) -> TriggerPoolSeedPolicy {
        self.pool_seed_override
            .map(TriggerPoolSeedPolicy::Seeded)
            .unwrap_or(TriggerPoolSeedPolicy::ArmAll)
    }
}

enum PoolSeedArg {
    Absent,
    Valid(u64),
    Invalid(String),
}

/// Deferred-startup owner. Carries the raw inputs needed to construct the entire
/// `Session` after the first visible logo frame paints. It hands its raw argv to
/// [`Session::build`], the sole session construction site, which builds every
/// session-lifetime field (options completion, audio, the scripting core, input/UI/modal
/// group, and the net endpoint). It is taken and consumed exactly once by
/// `App::install_pending_session`; suspend/resume keeps it unconsumed until the
/// install commits, so a resume that re-enters the splash loop never runs deferred
/// init twice. See: context/lib/boot_sequence.md §1, §5.
pub(crate) struct PendingSessionInit {
    /// Full `argv` (including `argv[0]`). Net args are parsed inside
    /// `Session::build` — never before the first visible frame.
    /// See: context/lib/networking.md.
    raw_args: Vec<String>,
    /// Per-user directories resolved once at stage 1; every settings and
    /// save-file read and write takes them from here, never re-resolving.
    app_dirs: AppDirs,
    boot_options: crate::options::boot::BootOptions,
}

impl PendingSessionInit {
    pub(crate) fn player_options(&self) -> &crate::options::PlayerOptions {
        self.boot_options.options()
    }

    /// Construct the whole `Session` after the first logo frame and install it
    /// into `app.session`. `Session::build` runs synchronously, whole-or-nothing:
    /// it builds options completion, the fault-tolerant audio subsystem, the scripting
    /// core + input/UI/modal group, and the net endpoint (degrading to
    /// single-player on parse/transport failure). It records the
    /// `audio_init_complete`, `script_runtime_ctor`, and `net_endpoint_complete`
    /// boot-timing marks; this method records the trailing `session_init_complete`
    /// mark once the session is installed.
    ///
    /// Returns `Err` if the `Session` build fails; the caller stores it in
    /// `exit_result`, logs, exits the event loop, and early-returns from the
    /// install frame so no later step runs against a `None` session.
    ///
    /// Caller guards single-commit via `Option::take` on `app.pending_session`,
    /// so this never runs twice across a suspend/resume.
    pub(crate) fn install(self, app: &mut App) -> Result<()> {
        // The sole session construction site. A hard failure (script-runtime
        // construction) propagates so the caller exits boot; audio and net
        // degrade in place inside `build`. `boot_timings` is threaded in so the
        // deferred-session marks record behind first pixels.
        // See: context/lib/boot_sequence.md §1.
        let session = crate::session::Session::build(
            &self.raw_args,
            &app.core_root,
            &self.app_dirs,
            self.boot_options,
            &mut app.boot_timings,
        )
        .context("failed to build session")?;
        app.session = Some(session);
        app.boot_timings.record("session_init_complete");
        Ok(())
    }
}

/// Build the boot-lifetime `App` state (stages 1-3 of the boot order; stage 4 —
/// window + boot-ready renderer — fires later in `resumed()`) and the winit
/// event loop, returning the constructed `App` in the `Booting` state.
///
/// Ordering: minimal pre-event-loop work (logging, boot-timing setup, raw arg
/// collection, content-root / boot-map selection, app-name / per-user directory
/// resolution — which can fail boot) runs first, THEN
/// `EventLoop::new`. The entire `Session` (options completion, audio, the scripting
/// bootstrap, the input/UI/modal group, and the net endpoint) is constructed
/// post-first-pixel by `Session::build` through `PendingSessionInit`. Mod init,
/// the hot-reload watcher, debug-UI lazy-init, and the boot level-load request
/// likewise run on the splash frame loop so the first splash frame paints before
/// any of that.
/// See: context/lib/boot_sequence.md §1.
pub(crate) fn build_session() -> Result<BootSession> {
    // Timing starts at session construction so the first stage captures the
    // args_parsed → wgpu_init gap. See `StartupTimings` doc comment for
    // the per-line stage layout.
    let mut boot_timings = StartupTimings::new();

    // Minimal pre-event-loop work: raw args plus just enough parsing to identify
    // the content root, optional boot map, and per-user directories. Net role is
    // intentionally NOT parsed here — it defers into `PendingSessionInit`.
    let args: Vec<String> = std::env::args().collect();
    // Parse once before either windowed or headless execution branches. The
    // resolved policy itself is chosen at each install so windowed restarts get
    // a new entropy seed while headless defaults to arm-all.
    let session_boot_config = SessionBootConfig::from_args(&args);
    let headless = headless_arg(&args);
    #[cfg(feature = "observe-live")]
    let observe_live_port = observe_live_port_arg(&args);

    // Static frame capture terminates the process instead of returning a
    // `BootSession`, so no event loop, window, or session is ever created. As
    // with `--headless`, detection remains outside its feature gate so a stock
    // binary can explain how to launch the mode.
    if let Some(scene_arg) = capture_arg(&args) {
        #[cfg(feature = "capture")]
        crate::capture::run_capture(scene_arg);
        #[cfg(not(feature = "capture"))]
        {
            let _ = scene_arg;
            eprintln!(
                "[Capture] `--capture` requires the `capture` feature; \
                 run it with an SDK bundle's authoring engine, `bin/postretro-engine`"
            );
            crate::telemetry::end_run_before_exit(1, "capture");
            std::process::exit(1);
        }
    }

    // Ahead of the headless branch: a run that draws reads the engine's art and
    // its bakes there.
    let core_root = postretro_ui::CoreRoot::from_flag(core_root_arg(&args));
    let baked_root = baked_root_arg(&args);

    // Headless observability batch mode terminates the process (exit code)
    // instead of returning a `BootSession`, so `main` never drives a windowless
    // event loop. Arg detection sits OUTSIDE the feature gate: the driver body is
    // feature-gated, but the diagnostic for a build without the feature must be
    // reachable so `--headless` on a stock binary fails loudly.
    if let Some(runspec_arg) = headless {
        #[cfg(feature = "observability")]
        crate::observability::run_headless(
            runspec_arg,
            session_boot_config.headless_trigger_pool_policy(),
            &core_root,
            baked_root.as_deref(),
            ffmpeg_arg(&args),
        );
        #[cfg(not(feature = "observability"))]
        {
            let _ = runspec_arg;
            eprintln!(
                "[Headless] `--headless` requires the `observability` feature; \
                 run it with an SDK bundle's authoring engine, `bin/postretro-engine`"
            );
            crate::telemetry::end_run_before_exit(1, "headless");
            std::process::exit(1);
        }
    }

    // Camera-route playback reads and checks its pose file before the event
    // loop exists, so a bad file or launch stops before any window. A build
    // without it warns and runs as if the flags were unset.
    super::camera_route_flags::warn_camera_route_flags_without_feature(
        &args,
        cfg!(feature = "dev-tools"),
    );
    #[cfg(feature = "dev-tools")]
    let playback = crate::playback::Playback::from_args_or_exit(&args);

    // An input timeline is read here too, so a bad one stops before any window.
    // A build without it refuses the flag: played by nobody, the run never ends.
    #[cfg(feature = "dev-tools")]
    let play_input = crate::play_input::PlayInput::from_args_or_exit(&args);
    #[cfg(not(feature = "dev-tools"))]
    if play_input_arg(&args).is_some() {
        eprintln!(
            "[Play] `--play-input` requires the `dev-tools` feature; \
             run it with an SDK bundle's authoring engine, `bin/postretro-engine`"
        );
        crate::telemetry::end_run_before_exit(1, "play-input");
        std::process::exit(1);
    }

    let map_arg = resolve_map_path(&args);
    let content_root = resolve_content_root(&args, map_arg.as_deref())?;
    let map_path = boot_map_path(&args, map_arg.as_deref(), &content_root)?;
    let app_dirs = resolve_app_dirs(&args)?;
    let boot_options = crate::options::boot::BootOptions::load(app_dirs.settings_path());
    let windowed = args.iter().any(|arg| arg == WINDOWED_FLAG);
    // Logged because a `core/` the engine cannot find costs three
    // screens, a splash and the engine's sprites, and every one of those
    // degrades to a warning. The resolved root in the log is what makes the
    // absence attributable.
    log::info!("[Engine] Content root: {}", content_root.display());
    log::info!("[Engine] Core root: {}", core_root.path().display());
    log::info!("[Engine] Player data: {}", app_dirs.describe());
    // Logged for the same reason: a mismatch between this and the directory
    // `prl-build` wrote into surfaces only as per-texture placeholder warnings;
    // the two paths in the log are what makes that diagnosable.
    if let Some(baked_root) = baked_root.as_ref() {
        log::info!(
            "[Engine] Baked root: {} (materials at {})",
            baked_root.display(),
            baked_root.join("materials").display(),
        );
    }
    boot_timings.record("args_parsed");

    // Event loop is created AHEAD of the whole session build (options completion, audio,
    // the scripting bootstrap, and net-endpoint setup) so the window can come up
    // as early as practical. The entire `Session` is built post-first-pixel by
    // `PendingSessionInit::install`. See: context/lib/boot_sequence.md §1.
    let event_loop = EventLoop::new().context("failed to create event loop")?;
    boot_timings.record("event_loop_created");

    // Camera starts at a placeholder; level install's camera stage
    // (`install_level_camera_pose`) repositions it to the first
    // `player_spawn` or the level geometry center
    // (`spawn_position()`) when no player start exists.
    let initial_camera_pos = Vec3::new(0.0, 200.0, 500.0);
    let initial_state = InterpolableState::new(initial_camera_pos);
    let active_level_source: Option<LevelSource> = None;

    #[cfg(feature = "observe-live")]
    let observe_live = observe_live_port.map(|port| {
        // The level the run was launched with; empty for a frontend launch.
        // No level is active yet, so this is the boot map, not the live one.
        let map = map_path
            .as_ref()
            .map(|path| {
                crate::startup::lifecycle::level_identity(
                    &LevelSource::Path(path.clone()),
                    &content_root,
                )
            })
            .unwrap_or_default();
        crate::observe_live::spawn_observe_live_transport(
            port,
            crate::observe_live::ServerHello {
                protocol: crate::observe_live::OBSERVE_LIVE_PROTOCOL,
                map,
                engine: env!("CARGO_PKG_VERSION").to_string(),
                run: postretro_telemetry::global()
                    .map(|hub| hub.run_id().to_string())
                    .unwrap_or_default(),
            },
        )
    });

    let app = App {
        renderer: None,
        window_state: None,
        window_modes: crate::app::window_modes::WindowModes::new(windowed),
        level: None,
        level_data_row: None,
        nav_graph: None,
        npc_scheduler: None,
        map_path,
        content_root,
        baked_root,
        core_root,
        exit_result: Ok(()),
        camera: Camera::new(initial_camera_pos, 0.0, 0.0),
        // The entire `Session` (options, audio, scripting core, input/UI/modal
        // group, net endpoint) is built post-first-pixel by
        // `PendingSessionInit::install`; `None` through the boot phase.
        session: None,
        #[cfg(feature = "observe-live")]
        observe_live,
        remote_player_presentation: crate::netcode::ClientPresentationInputs::default(),
        crouch_toggle_active: false,
        sprint_toggle_active: false,
        ai_runtime: postretro_ai::AiRuntime::new(),
        cursor_pos: None,
        ui_wheel: None,
        nav_stick_tracker: input::StickNavTrackers::new(),
        frame_timing: FrameTiming::new(initial_state),
        view_feel_state: view_feel::ViewFeelState::default(),
        life_state_eye: Default::default(),
        view_feel_followed_pawn: None,
        view_feel_descriptor: None,
        diagnostic_inputs: input::DiagnosticInputs::new(input::default_diagnostic_chords()),
        capture_portal_walk_next_frame: false,
        frame_rate_meter: FrameRateMeter::new(),
        cpu_timer: crate::cpu_timing::CpuFrameTimer::new(crate::cpu_timing::gate_from_env()),
        title_buffer: String::with_capacity(256),
        last_title_update: Instant::now(),
        // Every session-lifetime field (scripting core, options, frontend, net
        // endpoint, audio, debug UI) is owned by `Session`, built post-first-pixel
        // by `PendingSessionInit::install`. See: context/lib/boot_sequence.md §1.
        mod_theme_override: ModThemeTokens::default(),
        switching: SwitchingDescriptor::default(),
        pending_mode_signal: None,
        pending_menu_toggle: false,
        accessibility_panel_was_open: false,
        pending_exit_to_desktop: false,
        ui_focused_id: None,
        collision_world: collision::CollisionWorld::new(),
        environment_volumes: postretro_collision::EnvironmentVolumes::empty(),
        environment_fluids: Default::default(),
        environment_fluid_source: Default::default(),
        fluid_surface_drift: Vec::new(),
        kinematic_mover_colliders: Vec::new(),
        kinematic_mover_tick_states: kinematic_mover::MoverTickStateTable::default(),
        presented_mover_poses: Default::default(),
        view_yaw_handoff: 0.0,
        drawn_glide_yaw: (None, 0.0),
        mover_yaw_carry_ground: postretro_foundation::GroundRef::Airborne,
        life_state_display: Default::default(),
        client_assist: Default::default(),
        trigger_bindings: crate::trigger_bindings::TriggerBindingTable::default(),
        teleporter_bindings: Default::default(),
        seam_stage: Default::default(),
        seam_bindings: Default::default(),
        item_points: Default::default(),
        seam_crossing: None,
        script_level_request_this_frame: false,
        ghost_bus: Default::default(),
        player_events: Default::default(),
        trigger_pool_report: crate::trigger_pools::TriggerPoolInstallReport::default(),
        client_fire_resolutions: Vec::new(),
        client_weapon: Default::default(),
        active_slot_resync: Default::default(),
        observer_weapon_cues: Vec::new(),
        pending_teleport_sounds: Vec::new(),
        client_predicted_shots: crate::weapon::ClientPredictedShots::new(),
        client_reload_edges: Default::default(),
        client_overheat_edges: Default::default(),
        host_spawn_points: Vec::new(),
        level_spawn_points: Vec::new(),
        spawn_poses: Default::default(),
        presentation: crate::scene_presentation::PresentationState::new(),
        #[cfg(all(debug_assertions, feature = "dev-tools"))]
        sky_preview: None,
        anim_time_scale: 1.0,
        boot_state: App::initial_boot_state(),
        splash_frame: 0,
        os_wait_from: None,
        last_resolve_at: None,
        boot_destination: None,
        pending_level_log: false,
        settle_summary: None,
        published_level_identity: None,
        committing_set: None,
        level_swap: None,
        pending_splash_override: None,
        boot_timings,
        session_boot_config,
        mod_timings: StartupTimings::new(),
        level_timings: StartupTimings::new(),
        active_level_tags: Vec::new(),
        active_level_source,
        active_level_host_named: false,
        level_stopped_by_session_end: false,
        backdrop_installed: false,
        pending_entry: None,
        text_entry_field: None,
        refused_text_entry: None,
        join_facts: Default::default(),
        in_app_host_port: crate::netcode::DEFAULT_HOST_PORT,
        client_left_in_control_drain: false,
        client_participated: false,
        received_final_character: None,
        received_host_loadout: None,
        boot_host_level_missing: false,
        last_relevel: None,
        level_load: None,
        level_loads: Default::default(),
        seam_pools: Default::default(),
        eye_cells: Default::default(),
        seam_transition: Default::default(),
        stage_retirements: Default::default(),
        load_pool: crate::load_pool::EngineLoadPool::shipped(),
        level_requests: VecDeque::new(),
        boot_load: false,
        pending_session: Some(PendingSessionInit {
            raw_args: args,
            app_dirs,
            boot_options,
        }),
        #[cfg(feature = "dev-tools")]
        debug_chase_agent: None,
        #[cfg(feature = "dev-tools")]
        blocking_volume_outlines: Default::default(),
        #[cfg(feature = "dev-tools")]
        playback,
        #[cfg(feature = "dev-tools")]
        play_input,
    };

    Ok(BootSession { event_loop, app })
}

/// Every flag naming a path, in one list, read by the scanner that extracts a
/// value and steps over another path flag's. `--mod` names a directory under
/// `content/` and `--app-name` the per-user config and data directories, each by
/// name; `--ffmpeg` names a program. The positional-map scan steps over every
/// registered flag's value instead (`cli_flags::FLAGS`).
const PATH_FLAGS: [&str; 5] = [
    MOD_FLAG,
    BAKED_ROOT_FLAG,
    CORE_ROOT_FLAG,
    APP_NAME_FLAG,
    FFMPEG_FLAG,
];

/// Recover the positional map-path argument (the raw-path dev bypass): the
/// first token that is neither a flag nor a value some registered flag
/// consumed. Value consumption comes from the flag registry, the same rule the
/// unknown-flag check uses, so a value — a `--password` above all, which would
/// name the level in load logs — is never taken as the map.
///
/// `--host`/`--connect` step over a following token under the same predicate
/// `postretro_netcode::parse_net_config` uses (non-empty, not `--`-prefixed),
/// so the two scans always agree on where a net value ends. That includes
/// `--host`'s optional port: a map placed directly after a bare `--host` is
/// taken as the port by both, and the net parser rejects it.
pub(crate) fn resolve_map_path(args: &[String]) -> Option<String> {
    let mut iter = args.iter().skip(1).peekable();
    while let Some(arg) = iter.next() {
        if let Some(spec) = super::cli_flags::lookup(arg) {
            if spec.takes_next(iter.peek().map(|value| value.as_str())) {
                let _ = iter.next();
            }
            continue;
        }
        // A `--flag=value` form carries its value inside one token.
        if arg.starts_with("--") {
            continue;
        }
        return Some(arg.clone());
    }
    None
}

/// Read the value of one [`PATH_FLAGS`] flag, in `--flag <value>` or
/// `--flag=<value>` form. The value is a path, or a bare name for `--mod` and
/// `--app-name`.
///
/// Shared by every flag in [`PATH_FLAGS`] so they cannot drift apart. The first
/// occurrence of the flag decides: absent, or present with no value — bare,
/// `--flag=`, or followed by another flag — yields `None`, and a later
/// occurrence is never consulted. A bare flag never silently resolves to the
/// current directory; callers that must refuse a nameless flag tell it from an
/// absent one with `names_flag`. The scan steps over the other path flags'
/// values so one flag never swallows another's.
fn path_flag_value(args: &[String], flag: &str) -> Option<PathBuf> {
    debug_assert!(
        PATH_FLAGS.contains(&flag),
        "every path-naming flag belongs in PATH_FLAGS",
    );
    let equals_form = format!("{flag}=");
    let mut iter = args.iter().skip(1).peekable();
    while let Some(arg) = iter.next() {
        if arg == flag {
            return iter
                .next_if(|value| !value.is_empty() && !value.starts_with("--"))
                .map(PathBuf::from);
        }
        if let Some(value) = arg.strip_prefix(equals_form.as_str()) {
            // An empty `--flag=` is the first occurrence like any other, so it
            // yields `None` here rather than letting a later occurrence win.
            return (!value.is_empty()).then(|| PathBuf::from(value));
        }
        if PATH_FLAGS.contains(&arg.as_str())
            && iter.peek().is_some_and(|value| !value.starts_with("--"))
        {
            let _ = iter.next();
        }
    }
    None
}

/// Parse the live-channel port without ever accepting a bindable address.
#[cfg(feature = "observe-live")]
pub(crate) fn observe_live_port_arg(args: &[String]) -> Option<u16> {
    use crate::startup::cli_flags::OBSERVE_LIVE_FLAG;
    let mut iter = args.iter().skip(1).peekable();
    while let Some(arg) = iter.next() {
        let value = if arg == OBSERVE_LIVE_FLAG {
            iter.next_if(|value| !value.starts_with("--"))
                .map(String::as_str)
        } else if let Some(value) = equals_value(arg, OBSERVE_LIVE_FLAG) {
            Some(value)
        } else {
            continue;
        };

        let Some(value) = value.filter(|value| !value.is_empty()) else {
            log::warn!(
                "[Observe live] --observe-live requires a localhost TCP port; live introspection disabled"
            );
            return None;
        };
        return match value.parse::<u16>() {
            Ok(port) if port != 0 => Some(port),
            _ => {
                log::warn!(
                    "[Observe live] invalid --observe-live port {value:?}; live introspection disabled"
                );
                None
            }
        };
    }
    None
}

/// Detect the optional trigger-pool seed. This intentionally keeps manual
/// argument scanning beside `--headless`/`--mod`: no CLI parser owns
/// boot arguments yet, and a malformed seed degrades to the mode default.
fn pool_seed_arg(args: &[String]) -> PoolSeedArg {
    let mut iter = args.iter().skip(1).peekable();
    while let Some(arg) = iter.next() {
        let value = if arg == POOL_SEED_FLAG {
            match iter.next_if(|value| !value.starts_with("--")) {
                Some(value) => value.as_str(),
                None => return PoolSeedArg::Invalid("<missing>".to_string()),
            }
        } else if let Some(value) = equals_value(arg, POOL_SEED_FLAG) {
            value
        } else {
            continue;
        };

        return match value.parse::<u64>() {
            Ok(seed) => PoolSeedArg::Valid(seed),
            Err(_) => PoolSeedArg::Invalid(value.to_string()),
        };
    }
    PoolSeedArg::Absent
}

/// Detect the headless observability batch-mode flag. Returns `Some(path)` when
/// `--headless <runspec>` / `--headless=<runspec>` is present (inner `None` when
/// the flag appears with no following value — the driver reports that as an
/// error), or `None` when the flag is absent. Kept beside the other arg helpers
/// and OUTSIDE the `observability` feature gate so a stock binary can still detect
/// the flag and emit the "rebuild with the feature" diagnostic.
pub(crate) fn headless_arg(args: &[String]) -> Option<Option<&str>> {
    file_arg(args, HEADLESS_FLAG)
}

/// Detect the static offscreen frame-capture flag. Like `headless_arg`, the
/// nested `Option` distinguishes absence from a flag with no scene argument so
/// the capture driver can issue the user-facing diagnostic.
pub(crate) fn capture_arg(args: &[String]) -> Option<Option<&str>> {
    file_arg(args, CAPTURE_FLAG)
}

/// The input timeline of `--play-input`, read as [`headless_arg`] reads its
/// runspec and outside its feature gate for the same reason.
pub(crate) fn play_input_arg(args: &[String]) -> Option<Option<&str>> {
    file_arg(args, PLAY_INPUT_FLAG)
}

/// The frame record of `--play-input-report`, read likewise.
#[cfg(any(test, feature = "dev-tools"))]
pub(crate) fn play_input_report_arg(args: &[String]) -> Option<Option<&str>> {
    file_arg(args, PLAY_INPUT_REPORT_FLAG)
}

/// The file `flag` names, as its own argument or after `=`. A following token
/// that is itself a flag is no value.
fn file_arg<'a>(args: &'a [String], flag: &str) -> Option<Option<&'a str>> {
    let mut iter = args.iter().skip(1).peekable();
    while let Some(arg) = iter.next() {
        if arg == flag {
            let value = iter.next_if(|value| !value.starts_with("--"));
            return Some(value.map(String::as_str));
        }
        if let Some(value) = equals_value(arg, flag) {
            return Some((!value.is_empty()).then_some(value));
        }
    }
    None
}

/// The raw `--mod <name>` / `--mod=<name>` value, before it is checked to be a
/// name. [`resolve_content_root`] turns it into `content/<name>`.
fn mod_arg(args: &[String]) -> Option<PathBuf> {
    path_flag_value(args, MOD_FLAG)
}

/// Detect `--baked-root <dir>` / `--baked-root=<dir>`: the directory that
/// *contains* `materials/`, not `materials/` itself.
///
/// A plain flag by design. The engine never learns what a project manifest is —
/// `postretro` discovers the project and passes the resolved directory on
/// the command line, so a manifest schema change stays a tool change.
///
/// Absent (the normal case, including every dev run and test) leaves the `.prm`
/// root exactly where `derive_prm_root_dev_layout` puts it. An empty value is
/// treated as absent rather than as the current directory.
fn baked_root_arg(args: &[String]) -> Option<PathBuf> {
    path_flag_value(args, BAKED_ROOT_FLAG)
}

/// Detect `--ffmpeg <path>` / `--ffmpeg=<path>`: the program a headless run
/// encodes its video with. A flag and not a runspec key, so a shared runspec
/// never chooses a program to run.
///
/// Refused with no value, as `--mod` is: a caller such as
/// `postretro run --ffmpeg "$FFMPEG"` with `FFMPEG` unset would otherwise get
/// the one on `PATH`.
#[cfg(feature = "observability")]
fn ffmpeg_arg(args: &[String]) -> Result<Option<PathBuf>> {
    match path_flag_value(args, FFMPEG_FLAG) {
        None if names_flag(args, FFMPEG_FLAG) => anyhow::bail!(
            "`{FFMPEG_FLAG}` needs a path — the ffmpeg program that encodes the video; \
             leave the flag out to use the `ffmpeg` on PATH"
        ),
        program => Ok(program),
    }
}

/// Detect `--core-root <dir>` / `--core-root=<dir>`: the directory that *holds*
/// the engine's own `ui/` and `textures/` trees — the `core/` directory itself.
///
/// The same shape as `--baked-root`, for the same reason: `core/` is resolved
/// from the engine's surroundings, and a launcher that pins the working
/// directory to a game project moves those surroundings out from under it. An
/// external project correctly has no `core/` of its own, so without this flag
/// the pause menu, frontend menu and on-screen keyboard are absent and
/// `load_named_tree` only warns.
///
/// Independent of `--mod` in both directions. `core/` is engine-owned: mounting
/// a game never replaces it, and relocating it never relocates game content.
///
/// Absent (the normal case, including every dev run and test) resolves `core/`
/// against the working directory exactly as before the flag existed.
fn core_root_arg(args: &[String]) -> Option<PathBuf> {
    path_flag_value(args, CORE_ROOT_FLAG)
}

/// Resolve the per-user config and data directories from `--app-name`, once.
///
/// Read like `--mod`: first occurrence wins, and a flag with no value — bare,
/// `--app-name=`, or followed by another flag — is refused rather than treated
/// as absent. A launcher whose package-name variable came out empty would
/// otherwise write its players' settings and saves under `postretro` with no
/// error.
fn resolve_app_dirs(args: &[String]) -> Result<AppDirs> {
    match path_flag_value(args, APP_NAME_FLAG) {
        Some(name) => {
            let name = name.to_string_lossy();
            validate_app_name(&name).map_err(anyhow::Error::msg)?;
            Ok(AppDirs::resolve(Some(&name)))
        }
        None if names_flag(args, APP_NAME_FLAG) => anyhow::bail!(
            "{APP_NAME_FLAG} needs a name — the game's package name, which names its \
             settings and save directory"
        ),
        None => Ok(AppDirs::resolve(None)),
    }
}

/// Select the content root: `content/<name>` for `--mod <name>`, otherwise the
/// root derived from the map path (or the dev default).
///
/// The retired `--content-root <path>` is refused by name, with a pointer to
/// `--mod`, rather than ignored: the launch named a content directory and would
/// otherwise boot a different mod without an error.
///
/// A `--mod` with no name — bare, `--mod=`, or followed by another flag — is
/// refused too. Treating it as absent would boot the map-derived or default
/// mod, and a caller such as `postretro run --mod "$MOD"` with `MOD`
/// unset would get the wrong mod with no error.
fn resolve_content_root(args: &[String], map_path: Option<&str>) -> Result<PathBuf> {
    if names_flag(args, CONTENT_ROOT_FLAG) {
        anyhow::bail!(
            "--content-root was removed; select a mod by name with --mod <name> \
             (for `{CONTENT_DIR}/dev`, pass `--mod dev`)"
        );
    }
    match mod_arg(args) {
        Some(name) => mod_content_root(&name),
        None if names_flag(args, MOD_FLAG) => anyhow::bail!(
            "--mod needs a mod name — a directory directly under `{CONTENT_DIR}/` \
             (for `{CONTENT_DIR}/dev`, pass `--mod dev`)"
        ),
        None => Ok(content_root_from_map(map_path)),
    }
}

/// Whether `flag` appears at all, in `--flag`, `--flag <value>`, or
/// `--flag=<value>` form.
fn names_flag(args: &[String], flag: &str) -> bool {
    let equals_form = format!("{flag}=");
    args.iter()
        .skip(1)
        .any(|arg| arg == flag || arg.starts_with(&equals_form))
}

/// `content/<name>` for a mod name, refusing anything that is not one plain
/// directory name. A path is refused rather than joined: `--mod content/dev`
/// would otherwise resolve `content/content/dev`, and every mod path the
/// engine derives from it (scripts, `baked/` materials) would miss without an
/// error at the flag that caused it. A leading `-` is refused to match the
/// tool's manifest check: in the split form such a name reads as a flag.
fn mod_content_root(name: &Path) -> Result<PathBuf> {
    let text = name.to_string_lossy();
    let is_plain_name = !text.is_empty()
        && text != "."
        && text != ".."
        && !text.starts_with('-')
        && !text.contains(['/', '\\', ':']);
    if !is_plain_name {
        anyhow::bail!(
            "--mod takes a mod name — a directory directly under `{CONTENT_DIR}/` — not a \
             path; got `{text}` (for `{CONTENT_DIR}/dev`, pass `--mod dev`)"
        );
    }
    Ok(Path::new(CONTENT_DIR).join(name))
}

/// The boot map to load, from the positional map argument.
///
/// The map is a plain path from the working directory, with or without
/// `--mod`, so the path a terminal tab-completes is the path that loads:
/// `postretro run` pins the working directory to the project root, where
/// `content/<mod>/maps/e1m1.prl` completes. An absolute path stays absolute.
///
/// With `--mod`, the map must exist and lie inside that mod's folder; anything
/// else is a boot error naming the folder. The level loads with the selected
/// mod's scripts, models, sounds and materials, and its identity — published to
/// co-op peers and observe-live — is its path inside the content root
/// (`path:maps/e1m1.prl`), so a map outside the folder would run against the
/// wrong content under a machine-specific identity. An accepted map is
/// returned as `content/<mod>/<path inside the mod>`, the form that identity
/// strips.
///
/// Without `--mod` the path is returned unchanged, and the content root is
/// derived from it instead ([`content_root_from_map`]).
fn boot_map_path(
    args: &[String],
    map_arg: Option<&str>,
    content_root: &Path,
) -> Result<Option<PathBuf>> {
    let Some(map_arg) = map_arg else {
        return Ok(None);
    };
    if mod_arg(args).is_none() {
        return Ok(Some(PathBuf::from(map_arg)));
    }
    let cwd = std::env::current_dir().context("failed to read the working directory")?;
    map_inside_mod(map_arg, content_root, &cwd).map(Some)
}

/// [`boot_map_path`]'s `--mod` rule against an explicit working directory.
fn map_inside_mod(map_arg: &str, content_root: &Path, cwd: &Path) -> Result<PathBuf> {
    use crate::startup::lifecycle::lexical_normalize;

    let map = Path::new(map_arg);
    let mod_folder = slash_path(content_root);
    let resolved = lexical_normalize(cwd.join(map));
    if !resolved.is_file() {
        let from = if map.is_absolute() {
            String::new()
        } else {
            format!(" (relative to {})", cwd.display())
        };
        // The likeliest miss is a path inside the mod folder, the form the map
        // argument took before it was read from the working directory.
        let in_mod = content_root.join(map);
        let hint = if map.is_relative() && cwd.join(&in_mod).is_file() {
            format!("; did you mean `{}`?", slash_path(&in_mod))
        } else {
            String::new()
        };
        anyhow::bail!("map not found: `{map_arg}`{from}{hint}");
    }
    let root = lexical_normalize(cwd.join(content_root));
    // Lexical first; then canonical, so a symlinked spelling of the same folder
    // (`/tmp` for `/private/tmp` on macOS) is still inside it.
    let within = strip_dir_prefix(&resolved, &root).or_else(|| {
        let map = std::fs::canonicalize(&resolved).ok()?;
        let root = std::fs::canonicalize(&root).ok()?;
        strip_dir_prefix(&map, &root)
    });
    match within {
        Some(within) => Ok(content_root.join(within)),
        None => anyhow::bail!(
            "map `{map_arg}` is outside the mod folder `{mod_folder}`; a level must lie inside \
             the mod being run, whose scripts and assets it loads with (to run another mod's \
             level, name that mod with --mod)"
        ),
    }
}

/// `path` with `root`'s components removed from its front, comparing each
/// component the way this platform's file system names directories.
fn strip_dir_prefix(path: &Path, root: &Path) -> Option<PathBuf> {
    let mut components = path.components();
    for root_component in root.components() {
        let component = components.next()?;
        if !same_dir_name(component.as_os_str(), root_component.as_os_str()) {
            return None;
        }
    }
    Some(components.collect())
}

/// A path for an error message, with `/` separators on every platform.
fn slash_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Windows and macOS file systems are case-insensitive by default, so
/// `Content` is `content` there.
const CASE_INSENSITIVE_PATHS: bool = cfg!(any(windows, target_os = "macos"));

/// Whether two directory names name the same directory on this platform.
fn same_dir_name(a: &OsStr, b: &OsStr) -> bool {
    if CASE_INSENSITIVE_PATHS {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Derive the content root from a map path: the map's grandparent directory
/// (`content/<mod>/maps/x.prl` → `content/<mod>`), falling back to the dev-default
/// root when no map is supplied. Windowed boot derives the root from argv; the
/// headless observability path reuses this against the runspec map path.
pub(crate) fn content_root_from_map(map_path: Option<&str>) -> PathBuf {
    postretro_level_format::content_root::content_root_for_map(Path::new(
        map_path.unwrap_or(DEFAULT_MAP_PATH),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_root_from_map_returns_grandparent_for_standard_path() {
        assert_eq!(
            content_root_from_map(Some("content/dev/maps/campaign-test.prl")),
            PathBuf::from("content/dev"),
        );
    }

    #[test]
    fn content_root_from_map_returns_grandparent_for_mod_path() {
        assert_eq!(
            content_root_from_map(Some("content/example/maps/e1m1.prl")),
            PathBuf::from("content/example"),
        );
    }

    // Regression: `Path::new("maps/test.prl").parent().and_then(parent)` returns
    // `Some("")` (an empty path), not `None`, so the prior `unwrap_or` fallback
    // was bypassed and the function returned `""` instead of `"."`.
    #[test]
    fn content_root_from_map_returns_dot_for_single_segment_parent() {
        assert_eq!(
            content_root_from_map(Some("maps/test.prl")),
            PathBuf::from(".")
        );
    }

    #[test]
    fn content_root_from_map_returns_dot_for_bare_filename() {
        assert_eq!(content_root_from_map(Some("test.prl")), PathBuf::from("."));
    }

    #[test]
    fn start_pose_is_handed_out_to_the_first_install_only() {
        let args: Vec<String> = ["postretro", "--start-pose", "1,2,3,90,0", "maps/probe.prl"]
            .into_iter()
            .map(str::to_string)
            .collect();
        let mut config = SessionBootConfig::from_args(&args);
        let pose = config
            .take_start_pose()
            .expect("first install gets the pose");
        assert_eq!(pose.position, glam::Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(
            config.take_start_pose(),
            None,
            "later installs use the map spawn"
        );
    }

    #[test]
    fn resolve_map_path_skips_start_pose_value() {
        let args: Vec<String> = ["postretro", "--start-pose", "1,2,3,0,0", "maps/probe.prl"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(resolve_map_path(&args).as_deref(), Some("maps/probe.prl"));
    }

    #[test]
    fn resolve_map_path_skips_camera_route_flag_values() {
        let args: Vec<String> = [
            "postretro",
            "--camera-route",
            "r.txt",
            "--camera-route-hold",
            "60",
            "--camera-route-report",
            "out.json",
            "--camera-route-pacing",
            "frame-locked",
            "--camera-route-stall-timeout",
            "30",
            "--record-camera-route",
            "rec.txt",
            "map.prl",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();
        assert_eq!(resolve_map_path(&args).as_deref(), Some("map.prl"));
        let args: Vec<String> = ["postretro", "--camera-route", "r.txt", "map.prl"]
            .into_iter()
            .map(str::to_string)
            .collect();
        assert_eq!(resolve_map_path(&args).as_deref(), Some("map.prl"));
    }

    #[test]
    fn resolve_map_path_returns_none_when_no_positional_map_is_supplied() {
        let args = vec!["postretro".to_string()];
        assert_eq!(resolve_map_path(&args), None);
    }

    #[test]
    fn pool_seed_arg_accepts_split_and_equals_forms_at_u64_boundaries() {
        let split = vec![
            "postretro".to_string(),
            "--pool-seed".to_string(),
            "0".to_string(),
        ];
        assert_eq!(
            SessionBootConfig::from_args(&split).headless_trigger_pool_policy(),
            TriggerPoolSeedPolicy::Seeded(0)
        );

        let equals = vec!["postretro".to_string(), format!("--pool-seed={}", u64::MAX)];
        assert_eq!(
            SessionBootConfig::from_args(&equals).headless_trigger_pool_policy(),
            TriggerPoolSeedPolicy::Seeded(u64::MAX)
        );
    }

    #[test]
    fn invalid_or_missing_pool_seed_uses_headless_arm_all_policy() {
        for args in [
            vec!["postretro".to_string(), "--pool-seed".to_string()],
            vec![
                "postretro".to_string(),
                "--pool-seed=not-a-number".to_string(),
            ],
            vec![
                "postretro".to_string(),
                "--pool-seed".to_string(),
                "18446744073709551616".to_string(),
            ],
        ] {
            assert_eq!(
                SessionBootConfig::from_args(&args).headless_trigger_pool_policy(),
                TriggerPoolSeedPolicy::ArmAll
            );
        }
    }

    #[test]
    fn content_root_from_map_uses_default_dev_root_without_map() {
        assert_eq!(content_root_from_map(None), PathBuf::from("content/dev"));
    }

    #[test]
    fn prm_root_flag_parses_in_split_and_equals_forms() {
        let split = vec![
            "postretro".to_string(),
            "--baked-root".to_string(),
            "/project/baked".to_string(),
        ];
        assert_eq!(
            baked_root_arg(&split),
            Some(PathBuf::from("/project/baked"))
        );

        let equals = vec![
            "postretro".to_string(),
            "--baked-root=/project/baked".to_string(),
        ];
        assert_eq!(
            baked_root_arg(&equals),
            Some(PathBuf::from("/project/baked"))
        );

        assert_eq!(baked_root_arg(&["postretro".to_string()]), None);
        // A bare flag must not silently resolve to the current directory.
        assert_eq!(
            baked_root_arg(&["postretro".to_string(), "--baked-root".to_string()]),
            None
        );
    }

    /// `--baked-root` takes a value, so the positional-map-path scan has to skip
    /// it. Before the flag was added to that scan's list, a run with
    /// `--baked-root <dir>` and no map loaded `<dir>` as the map — and derived
    /// the content root from it.
    #[test]
    fn prm_root_flag_value_is_not_mistaken_for_the_map_path() {
        let args = vec![
            "postretro".to_string(),
            "--baked-root".to_string(),
            "/project/baked".to_string(),
        ];
        assert_eq!(resolve_map_path(&args), None);

        let with_map = vec![
            "postretro".to_string(),
            "--baked-root".to_string(),
            "/project/baked".to_string(),
            "content/dev/maps/campaign-test.prl".to_string(),
        ];
        assert_eq!(
            resolve_map_path(&with_map).as_deref(),
            Some("content/dev/maps/campaign-test.prl"),
        );
    }

    #[test]
    fn core_root_flag_parses_in_split_and_equals_forms() {
        let split = vec![
            "postretro".to_string(),
            "--core-root".to_string(),
            "/install/core".to_string(),
        ];
        assert_eq!(core_root_arg(&split), Some(PathBuf::from("/install/core")));

        let equals = vec![
            "postretro".to_string(),
            "--core-root=/install/core".to_string(),
        ];
        assert_eq!(core_root_arg(&equals), Some(PathBuf::from("/install/core")));

        assert_eq!(core_root_arg(&["postretro".to_string()]), None);
        // A bare flag must not silently resolve to the current directory.
        assert_eq!(
            core_root_arg(&["postretro".to_string(), "--core-root".to_string()]),
            None
        );
        assert_eq!(
            core_root_arg(&["postretro".to_string(), "--core-root=".to_string()]),
            None
        );
    }

    /// The compatibility contract, asserted on the paths themselves rather than
    /// on the flag: with `--core-root` absent, both consumers resolve exactly
    /// what they resolved before the flag existed.
    #[test]
    fn without_the_core_root_flag_both_consumers_keep_the_working_directory_paths() {
        let args = vec![
            "postretro".to_string(),
            "--mod".to_string(),
            "levels".to_string(),
            "--baked-root".to_string(),
            "baked".to_string(),
            "maps/e1m1.prl".to_string(),
        ];
        let core_root = postretro_ui::CoreRoot::from_flag(core_root_arg(&args));

        assert_eq!(core_root.path(), Path::new("core"));
        for file in [
            "hud.json",
            "pauseMenu.json",
            "frontendMenu.json",
            "keyboard.json",
        ] {
            assert_eq!(
                core_root.ui_asset_path(file),
                PathBuf::from("core/ui").join(file),
            );
        }
        assert_eq!(
            crate::startup::SplashSource::base_path(&core_root),
            PathBuf::from("core/textures/splash/postretro-ascii-art.png"),
        );
    }

    /// With the flag, the descriptors and the splash both move under the named
    /// directory — the whole point of the flag, and the thing a launcher that
    /// pins the working directory to a game project depends on.
    #[test]
    fn a_named_core_root_relocates_the_descriptors_and_the_splash() {
        let args = vec![
            "postretro".to_string(),
            "--core-root".to_string(),
            "/install/core".to_string(),
        ];
        let core_root = postretro_ui::CoreRoot::from_flag(core_root_arg(&args));

        assert_eq!(
            core_root.ui_asset_path("frontendMenu.json"),
            PathBuf::from("/install/core/ui/frontendMenu.json"),
        );
        assert_eq!(
            crate::startup::SplashSource::base_path(&core_root),
            PathBuf::from("/install/core/textures/splash/postretro-ascii-art.png"),
        );
    }

    /// `--core-root` takes a value, so the positional-map-path scan has to skip
    /// it. Invariant 11: a value-taking flag missing from that scan leaves its
    /// *value* exposed, and the engine loads a directory as the level.
    #[test]
    fn core_root_flag_value_is_not_mistaken_for_the_map_path() {
        let args = vec![
            "postretro".to_string(),
            "--core-root".to_string(),
            "/install/core".to_string(),
        ];
        assert_eq!(resolve_map_path(&args), None);
        // And the content root is not derived from it either.
        assert_eq!(
            resolve_content_root(&args, resolve_map_path(&args).as_deref())
                .expect("no --mod falls back to the dev default"),
            PathBuf::from("content/dev"),
        );

        let with_map = vec![
            "postretro".to_string(),
            "--core-root".to_string(),
            "/install/core".to_string(),
            "content/dev/maps/campaign-test.prl".to_string(),
        ];
        assert_eq!(
            resolve_map_path(&with_map).as_deref(),
            Some("content/dev/maps/campaign-test.prl"),
        );
    }

    /// The structural half of invariant 11: every path-naming flag is
    /// stepped over by the positional-map scan. Adding a flag to `PATH_FLAGS`
    /// enrolls it here, so the next one cannot be half-wired.
    #[test]
    fn resolve_map_path_skips_every_path_naming_flag() {
        for flag in PATH_FLAGS {
            let split = vec![
                "postretro".to_string(),
                flag.to_string(),
                "/some/directory".to_string(),
            ];
            assert_eq!(resolve_map_path(&split), None, "{flag} value leaked");

            let with_map = vec![
                "postretro".to_string(),
                flag.to_string(),
                "/some/directory".to_string(),
                "maps/e1m1.prl".to_string(),
            ];
            assert_eq!(
                resolve_map_path(&with_map).as_deref(),
                Some("maps/e1m1.prl"),
                "{flag} displaced the map path",
            );

            let equals = vec![
                "postretro".to_string(),
                format!("{flag}=/some/directory"),
                "maps/e1m1.prl".to_string(),
            ];
            assert_eq!(
                resolve_map_path(&equals).as_deref(),
                Some("maps/e1m1.prl"),
                "{flag}=<dir> displaced the map path",
            );
        }
    }

    /// The three directory flags are mutually independent: none swallows
    /// another's value, in any order. `--core-root` in particular never becomes
    /// the content root — engine assets are not mod content.
    #[test]
    fn core_root_is_independent_of_the_mod_and_baked_roots() {
        let args = vec![
            "postretro".to_string(),
            "--core-root".to_string(),
            "/install/core".to_string(),
            "--mod".to_string(),
            "campaign".to_string(),
            "--baked-root".to_string(),
            "/project/baked".to_string(),
        ];
        assert_eq!(core_root_arg(&args), Some(PathBuf::from("/install/core")));
        assert_eq!(baked_root_arg(&args), Some(PathBuf::from("/project/baked")));
        assert_eq!(
            resolve_content_root(&args, None).expect("a mod name resolves"),
            PathBuf::from("content/campaign"),
        );

        // Reversed order resolves identically.
        let reversed = vec![
            "postretro".to_string(),
            "--baked-root".to_string(),
            "/project/baked".to_string(),
            "--mod".to_string(),
            "campaign".to_string(),
            "--core-root".to_string(),
            "/install/core".to_string(),
        ];
        assert_eq!(
            core_root_arg(&reversed),
            Some(PathBuf::from("/install/core"))
        );
        assert_eq!(
            baked_root_arg(&reversed),
            Some(PathBuf::from("/project/baked"))
        );
        assert_eq!(
            resolve_content_root(&reversed, None).expect("a mod name resolves"),
            PathBuf::from("content/campaign"),
        );
    }

    /// A flag whose value is missing does not consume the next flag, so the one
    /// after it still parses — the shared scanner's half of `mod_arg`'s existing
    /// guarantee, held for all three.
    #[test]
    fn a_directory_flag_without_a_value_does_not_eat_the_next_flag() {
        let args = vec![
            "postretro".to_string(),
            "--core-root".to_string(),
            "--mod".to_string(),
            "example".to_string(),
            "maps/dev.prl".to_string(),
        ];
        assert_eq!(core_root_arg(&args), None);
        assert_eq!(mod_arg(&args), Some(PathBuf::from("example")));
        assert_eq!(resolve_map_path(&args).as_deref(), Some("maps/dev.prl"));
    }

    /// `--baked-root` and `--mod` are independent: neither swallows the other's
    /// value, and the baked root never becomes the content root.
    #[test]
    fn prm_root_flag_and_mod_flag_stay_independent() {
        let args = vec![
            "postretro".to_string(),
            "--mod".to_string(),
            "campaign".to_string(),
            "--baked-root".to_string(),
            "/project/baked".to_string(),
        ];
        assert_eq!(
            resolve_content_root(&args, None).expect("a mod name resolves"),
            PathBuf::from("content/campaign")
        );
        assert_eq!(baked_root_arg(&args), Some(PathBuf::from("/project/baked")));

        // Reversed order resolves identically.
        let reversed = vec![
            "postretro".to_string(),
            "--baked-root".to_string(),
            "/project/baked".to_string(),
            "--mod".to_string(),
            "campaign".to_string(),
        ];
        assert_eq!(
            resolve_content_root(&reversed, None).expect("a mod name resolves"),
            PathBuf::from("content/campaign")
        );
        assert_eq!(
            baked_root_arg(&reversed),
            Some(PathBuf::from("/project/baked"))
        );
    }

    #[test]
    fn mod_arg_names_a_mod_under_the_content_directory() {
        let args = vec![
            "postretro".to_string(),
            "--mod".to_string(),
            "my-campaign".to_string(),
        ];
        assert_eq!(mod_arg(&args), Some(PathBuf::from("my-campaign")));
        assert_eq!(
            resolve_content_root(&args, None).expect("a mod name resolves"),
            PathBuf::from("content/my-campaign"),
        );
    }

    #[test]
    fn mod_arg_accepts_equals_form_without_creating_a_map_arg() {
        let args = vec!["postretro".to_string(), "--mod=my-campaign".to_string()];
        assert_eq!(mod_arg(&args), Some(PathBuf::from("my-campaign")));
        assert_eq!(resolve_map_path(&args), None);
        assert_eq!(
            resolve_content_root(&args, None).expect("a mod name resolves"),
            PathBuf::from("content/my-campaign"),
        );
    }

    /// `--mod` takes a name, not a path. A path is refused at the flag rather
    /// than joined under `content/`, where `--mod content/dev` would resolve
    /// `content/content/dev` and fail far from the cause.
    #[test]
    fn mod_arg_refuses_a_path_instead_of_a_name() {
        for value in [
            "content/dev",
            "content\\dev",
            "/project/levels",
            "C:dev",
            ".",
            "..",
            "-x",
        ] {
            let args = vec!["postretro".to_string(), format!("--mod={value}")];
            let error = resolve_content_root(&args, None)
                .expect_err("a path is not a mod name")
                .to_string();
            assert!(error.contains("--mod takes a mod name"), "{value}: {error}");
            assert!(error.contains(value), "{value}: {error}");
        }
    }

    /// The retired `--content-root` is refused by name. Silently ignoring it
    /// would leave its value to the positional-map scan, which would then load
    /// the directory as a level.
    #[test]
    fn the_retired_content_root_flag_is_refused_by_name() {
        for args in [
            &["--content-root", "content/example"][..],
            &["--content-root=content/example"][..],
        ] {
            let args: Vec<String> = std::iter::once("postretro")
                .chain(args.iter().copied())
                .map(String::from)
                .collect();
            let error = resolve_content_root(&args, None)
                .expect_err("the retired flag is refused")
                .to_string();
            assert!(error.contains("--content-root was removed"), "{error}");
            assert!(error.contains("--mod <name>"), "{error}");
        }
    }

    #[test]
    fn mod_arg_missing_value_does_not_consume_next_flag_or_corrupt_map_arg() {
        let args = vec![
            "postretro".to_string(),
            "--mod".to_string(),
            "--baked-root".to_string(),
            "/project/baked".to_string(),
            "maps/dev.prl".to_string(),
        ];

        assert_eq!(mod_arg(&args), None);
        assert_eq!(baked_root_arg(&args), Some(PathBuf::from("/project/baked")));
        assert_eq!(resolve_map_path(&args).as_deref(), Some("maps/dev.prl"));
    }

    #[test]
    fn mod_arg_empty_equals_value_is_not_a_map_arg() {
        let args = vec![
            "postretro".to_string(),
            "--mod=".to_string(),
            "maps/dev.prl".to_string(),
        ];

        assert_eq!(mod_arg(&args), None);
        assert_eq!(resolve_map_path(&args).as_deref(), Some("maps/dev.prl"));
    }

    /// A `--mod` with no name is refused rather than treated as absent, which
    /// would boot the default mod — the outcome of an unset `--mod "$MOD"`.
    #[test]
    fn a_mod_flag_without_a_name_is_refused() {
        for args in [
            &["--mod"][..],
            &["--mod="][..],
            &["--mod=", "--mod", "dev"][..],
            &["--mod", "--baked-root", "/project/baked"][..],
            &["--mod", "", "maps/dev.prl"][..],
        ] {
            let args: Vec<String> = std::iter::once("postretro")
                .chain(args.iter().copied())
                .map(String::from)
                .collect();
            let error = resolve_content_root(&args, None)
                .expect_err("a nameless --mod is refused")
                .to_string();
            assert!(
                error.contains("--mod needs a mod name"),
                "{args:?}: {error}"
            );
        }
    }

    #[cfg(feature = "observability")]
    #[test]
    fn an_ffmpeg_flag_without_a_path_is_refused() {
        for args in [
            &["--headless", "run.json", "--ffmpeg"][..],
            &["--ffmpeg=", "--headless", "run.json"][..],
            &["--ffmpeg", "--headless", "run.json"][..],
            &["--ffmpeg", "", "--headless", "run.json"][..],
            &["--ffmpeg=", "--ffmpeg", "ffmpeg"][..],
        ] {
            let error = ffmpeg_arg(&argv(args))
                .expect_err("an --ffmpeg that names nothing is refused")
                .to_string();
            assert!(
                error.contains("`--ffmpeg` needs a path"),
                "{args:?}: {error}"
            );
        }
        assert_eq!(
            ffmpeg_arg(&argv(&["--headless", "run.json"])).unwrap(),
            None
        );
        for args in [
            &["--ffmpeg", "bin/ffmpeg"][..],
            &["--ffmpeg=bin/ffmpeg"][..],
        ] {
            assert_eq!(
                ffmpeg_arg(&argv(args)).unwrap(),
                Some(PathBuf::from("bin/ffmpeg"))
            );
        }
    }

    #[test]
    fn resolve_map_path_skips_mod_value() {
        let args = vec![
            "postretro".to_string(),
            "--mod".to_string(),
            "my-campaign".to_string(),
        ];
        assert_eq!(resolve_map_path(&args), None);
    }

    #[test]
    fn resolve_map_path_returns_bare_map_after_selected_mod() {
        let args = vec![
            "postretro".to_string(),
            "--mod".to_string(),
            "my-campaign".to_string(),
            "maps/dev-bypass.prl".to_string(),
        ];
        let map_path = resolve_map_path(&args);
        assert_eq!(map_path, Some("maps/dev-bypass.prl".to_string()));
        assert_eq!(
            resolve_content_root(&args, map_path.as_deref()).expect("a mod name resolves"),
            PathBuf::from("content/my-campaign"),
        );
    }

    fn boot_map(args: &[&str]) -> Result<Option<PathBuf>> {
        let args: Vec<String> = std::iter::once("postretro")
            .chain(args.iter().copied())
            .map(String::from)
            .collect();
        let map_arg = resolve_map_path(&args);
        let content_root = resolve_content_root(&args, map_arg.as_deref())?;
        boot_map_path(&args, map_arg.as_deref(), &content_root)
    }

    /// A project root holding `content/my-campaign/maps/e1m1.prl` and
    /// `content/other/maps/e1m1.prl`, for the `--mod` map rule.
    fn project_with_two_mods() -> tempfile::TempDir {
        let project = tempfile::tempdir().expect("temp project");
        for mod_name in ["my-campaign", "other"] {
            let maps = project.path().join("content").join(mod_name).join("maps");
            std::fs::create_dir_all(&maps).expect("maps folder");
            std::fs::write(maps.join("e1m1.prl"), b"").expect("level file");
        }
        std::fs::write(project.path().join("stray.prl"), b"").expect("stray level");
        project
    }

    fn mod_map(project: &Path, map: &str) -> Result<PathBuf> {
        map_inside_mod(map, &mod_content_root(Path::new("my-campaign"))?, project)
    }

    fn in_mod(within: &str) -> PathBuf {
        Path::new("content/my-campaign").join(within)
    }

    /// The map argument is a path from the working directory with or without
    /// `--mod` — `postretro run` pins that to the project root, so
    /// `content/<mod>/maps/e1m1.prl` is what a terminal tab-completes there.
    /// An accepted map comes back in its in-mod form, which level identity
    /// strips to `path:maps/e1m1.prl`.
    #[test]
    fn with_a_mod_the_map_argument_is_read_from_the_working_directory() {
        let project = project_with_two_mods();
        for map in [
            "content/my-campaign/maps/e1m1.prl",
            "./content/my-campaign/maps/e1m1.prl",
            "content/my-campaign/maps/../maps/e1m1.prl",
        ] {
            assert_eq!(
                mod_map(project.path(), map).expect("a map inside the mod loads"),
                in_mod("maps/e1m1.prl"),
                "{map}",
            );
        }
        // Case-insensitive file systems name the same folder either way.
        if CASE_INSENSITIVE_PATHS {
            assert_eq!(
                mod_map(project.path(), "Content/My-Campaign/maps/e1m1.prl")
                    .expect("a differently cased path loads"),
                in_mod("maps/e1m1.prl"),
            );
        }
    }

    #[test]
    fn with_a_mod_an_absolute_map_inside_the_mod_loads() {
        let project = project_with_two_mods();
        let absolute = project.path().join("content/my-campaign/maps/e1m1.prl");
        assert_eq!(
            mod_map(project.path(), &absolute.to_string_lossy()).expect("an absolute map loads"),
            in_mod("maps/e1m1.prl"),
        );
        // A different spelling of the same folder through a symlink still counts.
        let canonical = std::fs::canonicalize(&absolute).expect("canonical level");
        assert_eq!(
            mod_map(project.path(), &canonical.to_string_lossy())
                .expect("the canonical spelling loads"),
            in_mod("maps/e1m1.prl"),
        );
    }

    /// The old mod-relative form is now an ordinary relative path; when it
    /// misses, the error names the working directory and the path to pass.
    #[test]
    fn with_a_mod_a_missing_map_names_the_working_directory_and_the_likely_path() {
        let project = project_with_two_mods();
        let error = mod_map(project.path(), "maps/e1m1.prl")
            .expect_err("a mod-relative path misses from the project root")
            .to_string();
        assert!(error.contains("map not found: `maps/e1m1.prl`"), "{error}");
        assert!(
            error.contains(&project.path().display().to_string()),
            "{error}"
        );
        assert!(
            error.contains("did you mean `content/my-campaign/maps/e1m1.prl`?"),
            "{error}"
        );

        let nothing = mod_map(project.path(), "maps/nowhere.prl")
            .expect_err("a missing map is refused")
            .to_string();
        assert!(nothing.contains("map not found"), "{nothing}");
        assert!(!nothing.contains("did you mean"), "{nothing}");

        let folder = mod_map(project.path(), "content/my-campaign")
            .expect_err("the mod folder is not a map")
            .to_string();
        assert!(folder.contains("map not found"), "{folder}");
    }

    /// A map outside the selected mod would load with that mod's scripts and
    /// assets under a machine-specific identity, so it is refused, naming the
    /// folder it must lie in.
    #[test]
    fn with_a_mod_a_map_outside_the_mod_folder_is_refused() {
        let project = project_with_two_mods();
        let outside = [
            "content/other/maps/e1m1.prl".to_string(),
            "content/my-campaign/../other/maps/e1m1.prl".to_string(),
            "stray.prl".to_string(),
            project
                .path()
                .join("content/other/maps/e1m1.prl")
                .to_string_lossy()
                .into_owned(),
        ];
        for map in &outside {
            let error = mod_map(project.path(), map)
                .expect_err("a map outside the mod is refused")
                .to_string();
            assert!(
                error.contains("is outside the mod folder `content/my-campaign`"),
                "{map}: {error}"
            );
            assert!(error.contains("name that mod with --mod"), "{map}: {error}");
        }
    }

    /// Without `--mod` nothing is checked: the map is read from the working
    /// directory and the content root is derived from it.
    #[test]
    fn without_a_mod_the_map_argument_is_read_from_the_working_directory() {
        assert_eq!(
            boot_map(&["content/dev/maps/campaign-test.prl"]).expect("a raw map resolves"),
            Some(PathBuf::from("content/dev/maps/campaign-test.prl")),
        );
        assert_eq!(
            boot_map(&["--mod", "my-campaign"]).expect("no map is not an error"),
            None,
        );
    }

    #[test]
    fn headless_arg_absent_returns_none() {
        let args = vec!["postretro".to_string()];
        assert_eq!(headless_arg(&args), None);
    }

    #[test]
    fn headless_arg_captures_following_runspec_path() {
        let args = vec![
            "postretro".to_string(),
            "--headless".to_string(),
            "run.json".to_string(),
        ];
        assert_eq!(headless_arg(&args), Some(Some("run.json")));
    }

    #[test]
    fn headless_arg_present_without_value_is_some_none() {
        // A trailing `--headless` (or one followed by another flag) is detected,
        // but with no path — the driver reports the missing runspec.
        let args = vec!["postretro".to_string(), "--headless".to_string()];
        assert_eq!(headless_arg(&args), Some(None));

        let args = vec![
            "postretro".to_string(),
            "--headless".to_string(),
            "--mod".to_string(),
        ];
        assert_eq!(headless_arg(&args), Some(None));
    }

    #[test]
    fn headless_arg_accepts_equals_form() {
        let args = vec!["postretro".to_string(), "--headless=run.json".to_string()];
        assert_eq!(headless_arg(&args), Some(Some("run.json")));
    }

    #[test]
    fn capture_arg_absent_returns_none() {
        let args = vec!["postretro".to_string()];
        assert_eq!(capture_arg(&args), None);
    }

    #[test]
    fn capture_arg_captures_following_scene_path() {
        let args = vec![
            "postretro".to_string(),
            "--capture".to_string(),
            "scene.json".to_string(),
        ];
        assert_eq!(capture_arg(&args), Some(Some("scene.json")));
    }

    #[test]
    fn capture_arg_present_without_value_is_some_none() {
        let args = vec!["postretro".to_string(), "--capture".to_string()];
        assert_eq!(capture_arg(&args), Some(None));

        let args = vec![
            "postretro".to_string(),
            "--capture".to_string(),
            "--mod".to_string(),
        ];
        assert_eq!(capture_arg(&args), Some(None));
    }

    #[test]
    fn capture_arg_accepts_equals_form() {
        let args = vec!["postretro".to_string(), "--capture=scene.json".to_string()];
        assert_eq!(capture_arg(&args), Some(Some("scene.json")));
    }

    #[test]
    fn resolve_map_path_skips_observe_live_port() {
        let args = vec![
            "postretro".to_string(),
            "--observe-live".to_string(),
            "8998".to_string(),
            "content/dev/maps/campaign-test.prl".to_string(),
        ];
        assert_eq!(
            resolve_map_path(&args),
            Some("content/dev/maps/campaign-test.prl".to_string()),
        );
    }

    /// `--host`'s optional port is stepped over like every other value-taking
    /// flag's value, with the net flag preceding the map — the shape the prior
    /// gap missed (`main.rs`'s `net_flags_do_not_clobber_positional_map_path`
    /// only covered the flag trailing the map).
    #[test]
    fn host_flag_value_is_not_mistaken_for_the_map_path() {
        let args = vec![
            "postretro".to_string(),
            "--host".to_string(),
            "30000".to_string(),
        ];
        assert_eq!(resolve_map_path(&args), None);

        let with_map = vec![
            "postretro".to_string(),
            "--host".to_string(),
            "30000".to_string(),
            "content/dev/maps/campaign-test.prl".to_string(),
        ];
        assert_eq!(
            resolve_map_path(&with_map).as_deref(),
            Some("content/dev/maps/campaign-test.prl"),
        );
    }

    /// `--password`'s value, the space form included, is never the map path.
    #[test]
    fn password_flag_value_is_not_mistaken_for_the_map_path() {
        let args = |rest: &[&str]| -> Vec<String> {
            std::iter::once("postretro")
                .chain(rest.iter().copied())
                .map(str::to_string)
                .collect()
        };
        assert_eq!(
            resolve_map_path(&args(&["--host", "--password", "hunter2"])),
            None
        );
        assert_eq!(
            resolve_map_path(&args(&["--host", "--password", "hunter2", "maps/x.prl"])).as_deref(),
            Some("maps/x.prl"),
        );
        assert_eq!(
            resolve_map_path(&args(&["--password", "", "maps/x.prl"])).as_deref(),
            Some("maps/x.prl"),
        );
    }

    /// Same coverage as above for `--connect`, whose address is required rather
    /// than optional, but is stepped over under the identical predicate.
    #[test]
    fn connect_flag_value_is_not_mistaken_for_the_map_path() {
        let args = vec![
            "postretro".to_string(),
            "--connect".to_string(),
            "127.0.0.1:27015".to_string(),
        ];
        assert_eq!(resolve_map_path(&args), None);

        let with_map = vec![
            "postretro".to_string(),
            "--connect".to_string(),
            "127.0.0.1:27015".to_string(),
            "maps/e1m1.prl".to_string(),
        ];
        assert_eq!(
            resolve_map_path(&with_map).as_deref(),
            Some("maps/e1m1.prl"),
        );
    }

    /// Regression: `postretro --mod dev --host 30000` (no CLI map at all) used
    /// to return "30000" as the positional map, and `boot_map_path` joined it
    /// under the mod root as `content/dev/30000`, failing the boot level load.
    /// This is also what `postretro run --host ...` hits, since the tool
    /// forwards args verbatim and always adds `--mod`.
    #[test]
    fn host_port_value_is_not_mistaken_for_the_map_path_with_mod() {
        assert_eq!(
            boot_map(&["--mod", "dev", "--host", "30000"]).expect("no map is not an error"),
            None,
        );
    }

    /// Same regression shape for `--connect`, the flag named in the bug report
    /// (`postretro --connect 127.0.0.1:27015` with `--mod`, and
    /// `postretro run --connect ...`, which always adds `--mod`).
    #[test]
    fn connect_address_value_is_not_mistaken_for_the_map_path_with_mod() {
        assert_eq!(
            boot_map(&["--mod", "dev", "--connect", "127.0.0.1:27015"])
                .expect("no map is not an error"),
            None,
        );
    }

    /// `--host` takes an OPTIONAL port, so a bare `--host` directly followed by
    /// a positional map is ambiguous at the token level: nothing distinguishes
    /// "no port, this token is the map" from "an invalid port". This scan does
    /// not try to disambiguate what `parse_net_config`
    /// (`crates/netcode/src/lib.rs`) itself does not: that parser's
    /// `iter.next_if(|v| !v.is_empty() && !v.starts_with("--"))` consumes the
    /// very same next token as the attempted port and then rejects it with a
    /// `NetArgError` (non-numeric), so `resolve_map_path` mirrors that
    /// consumption and also does not surface the token as the map. A caller
    /// must pass `--host <port>` before the map, or put the map before
    /// `--host`, to avoid tripping this.
    #[test]
    fn bare_host_directly_before_a_map_is_consumed_as_the_attempted_port() {
        let args = vec![
            "postretro".to_string(),
            "--host".to_string(),
            "content/dev/maps/campaign-test.prl".to_string(),
        ];
        assert_eq!(resolve_map_path(&args), None);
    }

    #[cfg(feature = "observe-live")]
    #[test]
    fn observe_live_port_arg_accepts_only_nonzero_u16_ports() {
        let split = vec![
            "postretro".to_string(),
            "--observe-live".to_string(),
            u16::MAX.to_string(),
        ];
        assert_eq!(observe_live_port_arg(&split), Some(u16::MAX));

        let equals = vec!["postretro".to_string(), "--observe-live=8998".to_string()];
        assert_eq!(observe_live_port_arg(&equals), Some(8998));

        let address = vec![
            "postretro".to_string(),
            "--observe-live=127.0.0.1:8998".to_string(),
        ];
        assert_eq!(observe_live_port_arg(&address), None);

        let too_large = vec!["postretro".to_string(), "--observe-live=65536".to_string()];
        assert_eq!(observe_live_port_arg(&too_large), None);

        let zero = vec!["postretro".to_string(), "--observe-live=0".to_string()];
        assert_eq!(observe_live_port_arg(&zero), None);
    }

    fn argv(args: &[&str]) -> Vec<String> {
        std::iter::once("postretro")
            .chain(args.iter().copied())
            .map(String::from)
            .collect()
    }

    /// Resolution against the same name, so a test can compare without
    /// depending on the host's directory layout.
    fn app_dirs_for(args: &[&str]) -> Result<AppDirs> {
        resolve_app_dirs(&argv(args))
    }

    #[test]
    fn app_name_flag_resolves_the_named_directories_in_both_forms() {
        let named = AppDirs::resolve(Some("my-game"));
        assert_eq!(app_dirs_for(&["--app-name", "my-game"]).unwrap(), named);
        assert_eq!(app_dirs_for(&["--app-name=my-game"]).unwrap(), named);
        assert_eq!(app_dirs_for(&[]).unwrap(), AppDirs::resolve(None));
    }

    /// P3: the first occurrence wins, as it does for `--mod`, so a caller's
    /// own `--app-name` ahead of a launcher's is the one honoured.
    #[test]
    fn app_name_given_twice_resolves_under_the_first() {
        assert_eq!(
            app_dirs_for(&["--app-name", "first", "--app-name", "second"]).unwrap(),
            AppDirs::resolve(Some("first")),
        );
    }

    /// P5: a nameless `--app-name` is a boot error, never the `postretro`
    /// fallback — an unset `--app-name "$PACKAGE"` would otherwise write a
    /// game's player data under the bare-launch directory.
    #[test]
    fn an_app_name_flag_without_a_name_is_refused() {
        for args in [
            &["--app-name"][..],
            &["--app-name="][..],
            &["--app-name=", "--app-name", "foo"][..],
            &["--app-name", "--mod", "dev"][..],
            &["--app-name", "", "maps/x.prl"][..],
        ] {
            let error = app_dirs_for(args)
                .expect_err("a nameless --app-name is refused")
                .to_string();
            assert!(
                error.contains("--app-name needs a name"),
                "{args:?}: {error}"
            );
        }
    }

    #[test]
    fn an_invalid_app_name_is_refused_naming_the_flag() {
        for name in ["", " ", ".", "..", "-x", "a/b", "a\\b", "C:"] {
            for args in [
                vec!["--app-name".to_string(), name.to_string()],
                vec![format!("--app-name={name}")],
            ] {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                let error = app_dirs_for(&args)
                    .expect_err("an invalid app name is refused")
                    .to_string();
                assert!(error.contains("--app-name"), "{args:?}: {error}");
            }
        }
        for name in ["my.game", "my-game", "my_game"] {
            assert_eq!(
                app_dirs_for(&["--app-name", name]).unwrap(),
                AppDirs::resolve(Some(name)),
            );
        }
    }

    /// P4: the launcher's shape — `--mod` and `--app-name`, no map — boots the
    /// frontend, and a map after `--app-name` is still the map.
    #[test]
    fn app_name_value_is_not_mistaken_for_the_map_path() {
        assert_eq!(
            boot_map(&["--mod", "dev", "--app-name", "my-game"]).unwrap(),
            None
        );
        assert_eq!(
            resolve_map_path(&argv(&["--app-name", "my-game", "maps/x.prl"])).as_deref(),
            Some("maps/x.prl"),
        );
        assert_eq!(
            boot_map(&["--app-name", "my-game", "maps/x.prl"]).unwrap(),
            Some(PathBuf::from("maps/x.prl")),
        );
    }

    /// The unknown-flag check passes `--flag=value` for every flag registered
    /// with the `=` form, so its parser must read that form, not drop it. A
    /// new value flag fails here until its parser is checked.
    #[test]
    fn every_registered_equals_form_is_read_by_its_parser() {
        use crate::startup::camera_route_flags::{
            CAMERA_ROUTE_FLAG, CAMERA_ROUTE_HOLD_FLAG, CAMERA_ROUTE_PACING_FLAG,
            CAMERA_ROUTE_REPORT_FLAG, CAMERA_ROUTE_STALL_TIMEOUT_FLAG,
            LIGHTMAP_FIRST_GENERATION_FLAG, PRESENT_MODE_FLAG, RECORD_CAMERA_ROUTE_FLAG,
            SH_FIRST_GENERATION_FLAG,
        };
        use crate::startup::cli_flags::{
            CONNECT_FLAG, FLAGS, HOST_FLAG, OBSERVE_LIVE_FLAG, PASSWORD_FLAG,
        };
        use crate::startup::start_pose::{START_POSE_FLAG, start_pose_arg};
        use postretro_netcode::{NetRole, parse_net_config};

        let mut checked = 0;
        for spec in FLAGS.iter().filter(|spec| spec.equals_form) {
            let name = spec.name;
            let launch = |value: &str| argv(&[&format!("{name}={value}")]);
            let read = match name {
                MOD_FLAG | BAKED_ROOT_FLAG | CORE_ROOT_FLAG | APP_NAME_FLAG | FFMPEG_FLAG => {
                    path_flag_value(&launch("x"), name) == Some(PathBuf::from("x"))
                }
                CONTENT_ROOT_FLAG => names_flag(&launch("x"), name),
                POOL_SEED_FLAG => matches!(pool_seed_arg(&launch("7")), PoolSeedArg::Valid(7)),
                HEADLESS_FLAG => headless_arg(&launch("r.json")) == Some(Some("r.json")),
                CAPTURE_FLAG => capture_arg(&launch("s.json")) == Some(Some("s.json")),
                PLAY_INPUT_FLAG => play_input_arg(&launch("p.json")) == Some(Some("p.json")),
                PLAY_INPUT_REPORT_FLAG => {
                    play_input_report_arg(&launch("r.jsonl")) == Some(Some("r.jsonl"))
                }
                START_POSE_FLAG => start_pose_arg(&launch("1,2,3,0,0")).is_some(),
                HOST_FLAG => {
                    parse_net_config(&launch("30000")).map(|net| net.role)
                        == Ok(NetRole::Host { port: 30000 })
                }
                CONNECT_FLAG => matches!(
                    parse_net_config(&launch("10.0.0.2")).map(|net| net.role),
                    Ok(NetRole::Connect { .. })
                ),
                PASSWORD_FLAG => {
                    parse_net_config(&launch("p")).map(|net| net.password)
                        == Ok(Some("p".to_string()))
                }
                #[cfg(feature = "observe-live")]
                OBSERVE_LIVE_FLAG => observe_live_port_arg(&launch("8998")) == Some(8998),
                // A build without the feature reads neither form.
                #[cfg(not(feature = "observe-live"))]
                OBSERVE_LIVE_FLAG => true,
                // One shared reader in `playback::args`; its tests cover each
                // flag's `=` form in a `dev-tools` build.
                CAMERA_ROUTE_FLAG
                | CAMERA_ROUTE_HOLD_FLAG
                | CAMERA_ROUTE_PACING_FLAG
                | CAMERA_ROUTE_REPORT_FLAG
                | CAMERA_ROUTE_STALL_TIMEOUT_FLAG
                | RECORD_CAMERA_ROUTE_FLAG
                | LIGHTMAP_FIRST_GENERATION_FLAG
                | SH_FIRST_GENERATION_FLAG
                | PRESENT_MODE_FLAG => true,
                other => panic!("no `=`-form parser check for {other}; add one here"),
            };
            assert!(read, "{name}=… is accepted by the check but not read");
            checked += 1;
        }
        assert!(checked >= 20, "only {checked} `=` forms checked");
    }
}
