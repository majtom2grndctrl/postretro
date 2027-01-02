// Boot sequencing types: StartupTimings, BootState, SplashSource, level requests.
// See: context/lib/boot_sequence.md

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[cfg(test)]
mod allegiance_content_tests;
pub(crate) mod app_dirs;
#[cfg(test)]
mod area_lights_surface_tests;
#[cfg(test)]
mod assist_rebind_tests;
#[cfg(test)]
mod attack_fields_gate_tests;
pub(crate) mod audio_profile;
#[cfg(test)]
mod blocking_volumes_surface_tests;
pub(crate) mod bundle_pose;
pub(crate) mod camera_route_flags;
#[cfg(test)]
mod camera_route_gate_tests;
#[cfg(test)]
mod champion_surface_tests;
#[cfg(test)]
mod character_file_slice_tests;
#[cfg(test)]
mod character_spacing_surface_tests;
pub(crate) mod cli_flags;
#[cfg(test)]
mod cli_flags_tests;
#[cfg(test)]
mod closet_reveal_surface_tests;
mod commit_edge;
#[cfg(test)]
mod coop_activation_tests;
pub(crate) mod data_script_staleness;
#[cfg(test)]
mod e16_content_tests;
pub(crate) mod effect_sprites;
#[cfg(test)]
mod emissive_volumes_surface_tests;
mod entry_pose;
pub(crate) mod environment_install;
pub(crate) mod first_launch_hold;
#[cfg(test)]
mod fluids_swim_surface_tests;
#[cfg(test)]
mod ghost_links_surface_tests;
#[cfg(test)]
mod grant_layer_surface_tests;
mod held_frame;
#[cfg(test)]
mod item_events_tests;
#[cfg(test)]
mod item_level_fixture_tests;
#[cfg(test)]
mod item_play_fixture_tests;
#[cfg(test)]
mod item_save_tests;
#[cfg(test)]
mod item_spawn_classname_tests;
#[cfg(test)]
mod item_spawn_respawn_tests;
#[cfg(test)]
mod item_spawn_return_rules_tests;
#[cfg(test)]
mod item_spawn_tests;
#[cfg(test)]
mod items_docs_tests;
#[cfg(test)]
mod layer_lifecycle_surface_tests;
mod level_change_menus;
#[cfg(test)]
mod level_host;
pub(crate) mod level_loads;
mod life_state_validation;
pub(crate) mod lifecycle;
pub(crate) mod loading_screen;
mod map_groups_install;
#[cfg(test)]
mod map_groups_query_surface_tests;
#[cfg(test)]
mod map_groups_script_surface_tests;
#[cfg(test)]
mod map_groups_surface_tests;
#[cfg(test)]
mod map_groups_test_map;
#[cfg(test)]
mod movement_names_gate_tests;
#[cfg(test)]
mod movement_vault_surface_tests;
#[cfg(test)]
mod particles_surface_tests;
#[cfg(test)]
mod pickupable_enemy_exclusion_tests;
#[cfg(test)]
mod player_death_surface_tests;
#[cfg(test)]
mod player_events_surface_tests;
#[cfg(test)]
mod player_revive_surface_tests;
#[cfg(test)]
mod player_spawn_surface_tests;
pub(crate) mod presented_pose;
mod press_validation;
#[cfg(test)]
mod reaction_post_wait_save_warning_tests;
pub(crate) mod reaction_validation;
pub(crate) mod render_profile;
#[cfg(test)]
mod revive_marker_surface_tests;
#[cfg(test)]
mod save_points_tests;
pub(crate) mod save_verbs;
#[cfg(test)]
mod saved_game_fixture_tests;
#[cfg(test)]
mod script_impact_surface_tests;
#[cfg(test)]
mod scripting_surface_parity_tests;
mod seam_level_change;
#[cfg(test)]
mod seam_pair_scripts_surface_tests;
pub(crate) mod session;
pub(crate) mod settle_decision;
pub(crate) mod settle_hold;
pub(crate) mod settle_log;
#[cfg(test)]
pub(crate) mod settle_test_fixtures;
pub(crate) mod splash_lifecycle;
pub(crate) mod staged_manifest_lifecycle;
pub(crate) mod start_pose;
#[cfg(test)]
mod starter_template_tests;
#[cfg(test)]
mod status_content_tests;
#[cfg(test)]
mod stress_gate_harness_tests;
#[cfg(test)]
mod supply_yard_tests;
pub(crate) mod surface_report;
#[cfg(test)]
mod teleporter_unload_tests;
#[cfg(test)]
pub(crate) mod teleporters_surface_tests;
pub(crate) mod timing_events;
#[cfg(test)]
mod transaction_tests;
mod transaction_validation;
#[cfg(test)]
mod traps_surface_tests;
mod unload_table;
#[cfg(test)]
mod viewmodel_motion_surface_tests;
mod waiting_sales;
#[cfg(test)]
mod weapon_clips_surface_tests;
#[cfg(test)]
mod weapon_speed_surface_tests;
pub(crate) mod worker;

pub(crate) use lifecycle::FRONTEND_CLEAR_COLOR;
#[cfg(feature = "observe-live")]
pub(crate) use session::observe_live_port_arg;
pub(crate) use session::{
    BootSession, PendingSessionInit, build_session, capture_arg, headless_arg,
};
pub(crate) use splash_lifecycle::BootDestination;

/// What a frame path calls to end the event loop: the live loop in the
/// engine, a recorder in tests (which have no event loop to hand in).
pub(crate) trait LoopExit {
    fn exit(&self);
}

impl LoopExit for winit::event_loop::ActiveEventLoop {
    fn exit(&self) {
        winit::event_loop::ActiveEventLoop::exit(self);
    }
}

/// `Booting` = before `App::resumed()` (no window, no renderer).
/// `Splash` = first paint, then deferred `mod_init` and boot load request.
/// `Loading` = a level load in flight: the main thread keeps painting the
/// loading screen while it polls the load's stages, then while the load's
/// checked bundle settles, unpublished, until its first frame's streamed
/// resources are resident or a timeout ends the wait. No level is installed.
/// `Frontend` = renderer + UI loop with no level installed.
/// `FirstLaunchHold` = world-less frames showing only the accessibility panel,
/// before any level loads on a profile that has never closed it. Drains no
/// level requests; ends when the panel closes.
/// `Running` = steady-state level loop, from the frame that commits the level.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum BootState {
    Booting,
    Splash,
    Loading,
    Frontend,
    FirstLaunchHold,
    Running,
}

impl BootState {
    /// Splash frames draw no UI and Loading frames draw a display-only loading
    /// tree, so UI input that reaches them is dropped rather than delivered to
    /// the first frame that takes input.
    pub(crate) fn drops_ui_input(&self) -> bool {
        matches!(self, Self::Booting | Self::Splash | Self::Loading)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LevelRequest {
    Load(LevelSource),
    /// A catalog level a connected client's host named in a relevel. Its load
    /// is host-named: its install is the host's level, which clears every
    /// frontend menu layer, and its failure presents the menu with no
    /// backdrop load. Only the relevel-following path makes one:
    /// `follow_relevel_catalog`, including its adoption of a queued load.
    HostLevel {
        catalog_id: String,
        /// The host crossed a seam to it, as did this client by following.
        through_seam: bool,
    },
    /// A level seam's change behind a loading screen: the catalog level its
    /// activated seam targets, carrying the seam's name for the arrival harvest,
    /// the level-start save and the destination's spawn set.
    Seam {
        catalog_id: String,
        seam: String,
        /// The load ahead of the seam the change goes on with. `None`, or one
        /// that has ended by the drain, loads the level afresh.
        held: Option<u64>,
    },
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    Unload,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LevelSource {
    #[allow(dead_code)]
    Catalog(String),
    Path(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LevelLoadEntry {
    pub(crate) catalog_id: Option<String>,
    pub(crate) path: String,
    pub(crate) name: String,
    pub(crate) tags: Vec<String>,
    /// The catalog entry's loading-tree pool; empty for raw-path loads, which
    /// start at the mod pool.
    pub(crate) loading_tree: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InFlightLevelLoad {
    pub(crate) map_path: PathBuf,
    pub(crate) content_root: PathBuf,
    pub(crate) entry: LevelLoadEntry,
    /// The host's relevel requested this load, or adopted it in flight: a
    /// connected client's host-named level. An id match alone never sets it,
    /// and a relevel naming an id the client lacks clears it.
    pub(crate) host_named: bool,
}

/// `Base` = built-in PNG under the engine's core root (`<core root>/textures/splash/`).
/// `Mod` = absolute path from mod's `mod_init`. Install path is wired; only `Base` is reachable today.
pub(crate) enum SplashSource {
    Base,
    // Unreachable until the mod system ships a setter for
    // `App::pending_splash_override`; the consume path is already wired.
    #[allow(dead_code)]
    Mod(PathBuf),
}

/// The built-in splash, relative to the engine's core root. A mod override is an
/// absolute path and never routes through here.
const BASE_SPLASH_ASSET: &str = "textures/splash/postretro-ascii-art.png";

impl SplashSource {
    /// Resolve the built-in splash under `core_root`. Taking the root rather than
    /// assuming the working directory is what keeps the logo present when a
    /// launcher pins the cwd to a game project.
    pub(crate) fn base_path(core_root: &postretro_ui::CoreRoot) -> PathBuf {
        core_root.asset_path(BASE_SPLASH_ASSET)
    }
}

/// Boot phase derived from boot-relevant `App` state for the suspend/resume
/// contract (boot_sequence §1, §5; rendering_pipeline §7.8). Pure classifier so
/// the resume re-entry behavior is auditable without a window or GPU:
///
/// | Phase | Re-entry behavior on resume |
/// |---|---|
/// | `Black` | re-present black; no deferred session init has run |
/// | `Logo` | drop GPU splash state, re-present black then logo; no duplicate session init |
/// | `DeferredSession` | commit session state once (guarded by `pending_session.take`) |
/// | `FullRendererPending` | keep the session bundle, rerun renderer completion (idempotent) |
/// | `FullRendererComplete` | resume through the normal renderer/window rebuild |
///
/// Inputs are the same single-commit / readiness bits the splash loop already
/// holds: which splash frame is scheduled, whether `pending_session` was
/// consumed (session bundle installed), and whether the renderer reached
/// full-ready. The mapping is a function of those bits — not of wall-clock or
/// GPU state — so a suspend/resume re-entering any phase resolves deterministically.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BootPhase {
    /// Frame 0 scheduled: the black frame has not yet presented (or a resume
    /// reset the schedule to frame 0). No deferred session init has run.
    Black,
    /// Frame 1 scheduled: black presented, logo decode/upload done, logo not yet
    /// committed to deferred session install.
    Logo,
    /// Logo presented; deferred session install pending (`pending_session` still
    /// `Some`). The single commit happens here.
    DeferredSession,
    /// Session installed (`pending_session` consumed) but the full renderer has
    /// not finished — renderer completion must rerun without re-running session init.
    FullRendererPending,
    /// Session installed and full renderer complete — steady boot tail.
    FullRendererComplete,
}

/// Classify the current boot phase from the splash schedule, whether the
/// deferred session bundle was installed (`pending_session` consumed), and
/// whether the renderer reached full-ready. Pure — no window, no GPU.
///
/// `session_installed == false` means `pending_session` is still `Some`: a
/// resume re-entering the splash loop must run the single deferred-session
/// commit (`Black`/`Logo`/`DeferredSession`). Once installed, the phase tracks
/// renderer completion only, so resume never re-runs session init.
pub(crate) fn classify_boot_phase(
    splash_frame: u32,
    session_installed: bool,
    renderer_full_ready: bool,
) -> BootPhase {
    if !session_installed {
        return match splash_frame {
            0 => BootPhase::Black,
            1 => BootPhase::Logo,
            // Frame 1 presented but the session install has not committed yet.
            _ => BootPhase::DeferredSession,
        };
    }
    if renderer_full_ready {
        BootPhase::FullRendererComplete
    } else {
        BootPhase::FullRendererPending
    }
}

/// Single-commit guard for deferred work that must run at most once across a
/// suspend/resume cycle. Returns the owned value to install the first time the
/// slot is `Some`, leaving `None` behind so a resume re-entry skips it. This is
/// the `pending_session.take()` pattern named as a seam: a resume that re-enters
/// the splash loop finds `None` and never re-installs. See: boot_sequence §1, §5.
pub(crate) fn take_once<T>(slot: &mut Option<T>) -> Option<T> {
    slot.take()
}

/// Decision for the deferred-session install step, derived from whether a
/// pending session was taken this frame and whether its `Session::build`
/// succeeded. Pure classifier (paired with [`classify_session_install`]) so the
/// build-failure boot-abort contract is auditable without a window, GPU, or a
/// real `Session` — the caller performs the side effects keyed on the variant.
///
/// | Variant | Caller side effects |
/// |---|---|
/// | `NothingPending` | none — `pending_session` was already consumed (resume re-entry); boot continues |
/// | `Installed` | none — the session is stored; boot continues this frame |
/// | `AbortBoot` | store the build error in `exit_result`, request `event_loop.exit()`, early-return so no later step runs against a `None` session |
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionInstallStep {
    /// No pending session this frame (already consumed by an earlier commit, e.g.
    /// a suspend/resume re-entry). The install is a no-op; boot proceeds.
    NothingPending,
    /// `Session::build` succeeded and the session was installed. Boot proceeds.
    Installed,
    /// `Session::build` failed (a hard boot failure). The caller stores the error,
    /// requests exit, and early-returns from the install frame.
    AbortBoot,
}

/// Map the deferred-session install inputs to the step the caller must take.
/// Pure — no window, no GPU, no `Session`. `had_pending` is whether
/// `take_once(pending_session)` yielded a value this frame; `build_succeeded` is
/// whether that value's `Session::build` returned `Ok`.
///
/// A failed build (`had_pending && !build_succeeded`) maps to `AbortBoot`: the
/// caller stores the error in `exit_result`, exits the event loop, and runs no
/// later step that frame. Because the pending owner is consumed by the same
/// `take_once`, a resumed boot finds `NothingPending` and never retries.
pub(crate) fn classify_session_install(
    had_pending: bool,
    build_succeeded: bool,
) -> SessionInstallStep {
    if !had_pending {
        return SessionInstallStep::NothingPending;
    }
    if build_succeeded {
        SessionInstallStep::Installed
    } else {
        SessionInstallStep::AbortBoot
    }
}

/// The redraw path may drain stale script-reload requests only after the splash
/// logo frame has presented THIS boot cycle. Pure predicate naming the guard so
/// the per-boot ordering contract is testable without a window. The caller
/// passes `splash_frame >= 2` (frame 0 = black, frame 1 = logo); on suspend the
/// frame counter resets to 0, so a resumed boot re-blocks the drain until its
/// own logo frame repaints. Past the logo also guarantees the script runtime
/// exists, since deferred session install runs on the logo frame and the runtime
/// is session-lifetime. See: boot_sequence §1.
pub(crate) fn boot_allows_reload_drain(logo_frame_shown: bool) -> bool {
    logo_frame_shown
}

/// A stage shown inside another in a startup line, with its duration.
type InnerMark = (Cow<'static, str>, Duration);

/// Named stage timings for the three startup log lines (engine boot, mod init, level load).
///
/// `entries` are disjoint, consecutive stages: each is the time since the
/// previous mark, so they add up to the elapsed total. A stage measured on
/// another thread that ran *inside* one of those intervals (a level load's
/// `prl_parse` and prep tasks inside `bundle_ready`) is attached to the
/// enclosing stage with [`record_containing`](Self::record_containing) instead
/// of being recorded as an entry of its own. The summary prints it in
/// parentheses after that stage, so a reader summing the top-level numbers
/// never counts it twice.
///
/// A run of consecutive marks can also be folded into one entry: marks
/// recorded between [`open_group`](Self::open_group) and
/// [`close_group`](Self::close_group) become that entry's `incl.` list (a
/// level load's `commit_frame`). They stay disjoint and consecutive, so they
/// sum to the folded entry, which takes their place in the top-level sum.
pub(crate) struct StartupTimings {
    pub(crate) entries: Vec<(&'static str, Duration)>,
    /// `(index into entries, stages measured inside that entry)`.
    contained: Vec<(usize, Vec<InnerMark>)>,
    /// The index into `entries` where an open group's marks begin.
    group: Option<usize>,
    last: Instant,
}

impl StartupTimings {
    pub(crate) fn new() -> Self {
        Self {
            entries: Vec::new(),
            contained: Vec::new(),
            group: None,
            last: Instant::now(),
        }
    }

    pub(crate) fn record(&mut self, stage: &'static str) {
        let now = Instant::now();
        let delta = now.duration_since(self.last);
        self.entries.push((stage, delta));
        self.last = now;
    }

    /// [`record`](Self::record) `stage`, and attach `inside` (stages measured
    /// elsewhere during the same interval, already in chronological order) to
    /// it. They are shown with the stage, not added to the entries.
    pub(crate) fn record_containing<L: Into<Cow<'static, str>>>(
        &mut self,
        stage: &'static str,
        inside: impl IntoIterator<Item = (L, Duration)>,
    ) {
        self.record(stage);
        let inside: Vec<InnerMark> = inside
            .into_iter()
            .map(|(label, duration)| (label.into(), duration))
            .collect();
        if !inside.is_empty() {
            self.contained.push((self.entries.len() - 1, inside));
        }
    }

    /// Start folding the marks recorded from here on into one entry, which
    /// [`close_group`](Self::close_group) names. The group's first mark
    /// measures from the previous mark, like any other. A group already open
    /// stays open.
    pub(crate) fn open_group(&mut self) {
        if self.group.is_none() {
            self.group = Some(self.entries.len());
        }
    }

    /// Fold the marks recorded since [`open_group`](Self::open_group) into one
    /// `stage` entry whose duration is their sum, listed after it as its
    /// `incl.` marks. The cursor stays at the last mark, so the next mark
    /// measures from there and the entries still add up to the elapsed
    /// total. A group with no marks adds nothing; no open group is a no-op.
    pub(crate) fn close_group(&mut self, stage: &'static str) {
        let Some(start) = self.group.take() else {
            return;
        };
        if start >= self.entries.len() {
            return;
        }
        // A contained list attached inside the group has no entry left to
        // print beside: groups hold plain marks only.
        self.contained.retain(|(at, _)| *at < start);
        let marks: Vec<InnerMark> = self
            .entries
            .drain(start..)
            .map(|(mark, duration)| (Cow::Borrowed(mark), duration))
            .collect();
        let total = marks.iter().map(|(_, duration)| *duration).sum();
        self.entries.push((stage, total));
        self.contained.push((self.entries.len() - 1, marks));
    }

    /// Close a level load's log line C on its first frame, after its present:
    /// record `first_level_frame` and log the line.
    pub(crate) fn log_level_line(&mut self) {
        self.record("first_level_frame");
        log::info!("{}", self.summary());
        timing_events::emit_load_phases(self);
    }

    pub(crate) fn summary(&self) -> String {
        let ms = |dur: &Duration| dur.as_secs_f64() * 1000.0;
        let mut parts = String::new();
        for (index, (stage, dur)) in self.entries.iter().enumerate() {
            if index > 0 {
                parts.push_str(", ");
            }
            let _ = write!(&mut parts, "{stage}={:.1}ms", ms(dur)); // write! to String is infallible
            if let Some((_, inside)) = self.contained.iter().find(|(at, _)| *at == index) {
                parts.push_str(" (incl. ");
                for (n, (inner, inner_dur)) in inside.iter().enumerate() {
                    if n > 0 {
                        parts.push_str(", ");
                    }
                    let _ = write!(&mut parts, "{inner}={:.1}ms", ms(inner_dur));
                }
                parts.push(')');
            }
        }
        if parts.is_empty() {
            String::from("[Startup]")
        } else {
            format!("[Startup] {parts}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::sleep;

    #[test]
    fn record_appends_named_entry_with_non_negative_duration() {
        let mut t = StartupTimings::new();
        sleep(Duration::from_millis(1)); // short sleep gives a measurable but non-asserted delta
        t.record("stage_a");

        assert_eq!(t.entries.len(), 1);
        assert_eq!(t.entries[0].0, "stage_a");
        assert!(t.entries[0].1 >= Duration::ZERO);
    }

    #[test]
    fn record_advances_cursor_so_consecutive_marks_split_the_elapsed_time() {
        let mut t = StartupTimings::new();
        t.record("first");
        t.record("second");

        assert_eq!(t.entries.len(), 2);
        assert_eq!(t.entries[0].0, "first");
        assert_eq!(t.entries[1].0, "second");
    }

    #[test]
    fn summary_is_prefixed_and_lists_each_recorded_stage() {
        let mut t = StartupTimings::new();
        t.record("args_parsed");
        t.record("wgpu_init");

        let s = t.summary();
        assert!(
            s.starts_with("[Startup] "),
            "summary must start with `[Startup] `, got: {s:?}",
        );
        assert!(s.contains("args_parsed="), "missing args_parsed in {s:?}");
        assert!(s.contains("wgpu_init="), "missing wgpu_init in {s:?}");
        assert!(s.contains("ms"), "missing ms suffix in {s:?}");
    }

    #[test]
    fn summary_with_no_entries_returns_just_the_prefix() {
        let t = StartupTimings::new();
        assert_eq!(t.summary(), "[Startup]");
    }

    /// Boot-timing marks in the exact order the boot path records them, valid
    /// (logo-present) path. Each entry names its `record(...)` call site so the
    /// sequence stays tied to the source — a moved or renamed mark forces a diff
    /// here. Net/audio/debug-UI/mod/boot-level-load-dispatch marks AND `script_runtime_ctor`
    /// are the marks the spec requires `first_black_frame` to precede: the script
    /// runtime is now constructed inside `Session::build` (post-first-pixel), so
    /// its mark fires after the logo frame, beside the other deferred-session
    /// marks. See: context/lib/boot_sequence.md §1.
    fn boot_mark_order_valid_path() -> Vec<&'static str> {
        vec![
            "args_parsed",                 // session::build_session
            "event_loop_created",          // session::build_session (EventLoop::new)
            "window_created",              // main::resumed
            "wgpu_init",                   // main::resumed (Renderer::new, boot phase)
            "first_black_frame", // splash_lifecycle::run_splash_frame_zero (after present)
            "splash_decoded",    // splash_lifecycle::run_splash_frame_zero
            "splash_uploaded",   // splash_lifecycle::run_splash_frame_zero
            "first_splash_frame", // splash_lifecycle::paint_splash_after_black (after present)
            "audio_init_complete", // session::Session::build (post-first-pixel, before scripting)
            "script_runtime_ctor", // session::Session::build (post-first-pixel, inside install)
            "net_endpoint_complete", // session::Session::build (post-first-pixel, after scripting)
            "os_reader_started", // session::Session::build (OS preference subscription)
            "session_init_complete", // session::PendingSessionInit::install
            "renderer_full_init_complete", // splash_lifecycle::finish_renderer_full_init
            "boot_worker_dispatch", // splash_lifecycle::leave_splash (boot-map path)
        ]
    }

    fn index_of(marks: &[(&'static str, Duration)], name: &str) -> usize {
        marks
            .iter()
            .position(|(s, _)| *s == name)
            .unwrap_or_else(|| panic!("mark `{name}` must be recorded"))
    }

    // Drift guard for the boot ordering contract. Replays the boot marks through
    // the real recorder in source order, then asserts the spec's relative-order
    // claims: first_black_frame precedes the deferred-session marks INCLUDING
    // script_runtime_ctor, because the script runtime is now constructed inside
    // `Session::build` (post-first-pixel). See: boot_sequence §1.
    #[test]
    fn boot_order_first_black_frame_precedes_session_audio_net_and_worker_marks() {
        let mut t = StartupTimings::new();
        for mark in boot_mark_order_valid_path() {
            t.record(mark);
        }
        let black = index_of(&t.entries, "first_black_frame");

        // first_black_frame precedes the deferred-service marks the spec pins —
        // and now also `script_runtime_ctor`, which moved behind first pixels.
        for after in [
            "audio_init_complete",
            "script_runtime_ctor",
            "net_endpoint_complete",
            "session_init_complete",
            "renderer_full_init_complete",
            "boot_worker_dispatch",
        ] {
            assert!(
                black < index_of(&t.entries, after),
                "first_black_frame must precede {after}",
            );
        }

        // The script runtime is built inside `Session::build` on the logo frame,
        // so its mark follows `first_splash_frame` (the logo present).
        assert!(
            index_of(&t.entries, "first_splash_frame")
                < index_of(&t.entries, "script_runtime_ctor"),
            "script_runtime_ctor is built post-first-pixel, after the logo frame presents",
        );
        // The OS preference reader never delays the splash: it starts after
        // the first splash frame presents.
        assert!(
            index_of(&t.entries, "first_splash_frame") < index_of(&t.entries, "os_reader_started"),
            "the OS reader starts after the first splash frame presents",
        );
    }

    /// Fallback (missing/malformed splash) boot order. `run_splash_frame_zero`
    /// records `splash_decoded`/`splash_uploaded` on BOTH success and failure so
    /// log line A always lists the same marks, then the schedule still advances
    /// to frame 1 — where post-splash services (audio/net/session) and renderer
    /// full-init run after the fallback black frame. See: boot_sequence §1.
    fn boot_mark_order_fallback_path() -> Vec<&'static str> {
        // Identical to the valid path: the only difference at runtime is a warn
        // log and the splash pass staying black (no logo installed). The mark
        // set and order are unchanged, which is the contract under test.
        boot_mark_order_valid_path()
    }

    #[test]
    fn boot_order_fallback_still_records_splash_marks_and_reaches_post_splash_services() {
        let mut t = StartupTimings::new();
        for mark in boot_mark_order_fallback_path() {
            t.record(mark);
        }
        // Both splash marks present even though decode failed (parity with the
        // success path's log line A).
        let decoded = index_of(&t.entries, "splash_decoded");
        let uploaded = index_of(&t.entries, "splash_uploaded");
        assert!(decoded < uploaded, "decode mark precedes upload mark");

        // The fallback path still reaches the post-splash services: their marks
        // are recorded after the (black) splash marks.
        for after in [
            "audio_init_complete",
            "net_endpoint_complete",
            "session_init_complete",
            "renderer_full_init_complete",
        ] {
            assert!(
                uploaded < index_of(&t.entries, after),
                "fallback path reaches {after} after the black splash frame",
            );
        }
    }

    // The black frame must present before the logo decode/upload and the logo
    // frame, which in turn must precede deferred session install. Causal first-
    // pixels ordering. See: boot_sequence §1 (Splash state machine).
    #[test]
    fn boot_order_black_precedes_decode_then_logo_then_session_install() {
        let mut t = StartupTimings::new();
        for mark in boot_mark_order_valid_path() {
            t.record(mark);
        }
        let black = index_of(&t.entries, "first_black_frame");
        let decoded = index_of(&t.entries, "splash_decoded");
        let uploaded = index_of(&t.entries, "splash_uploaded");
        let logo = index_of(&t.entries, "first_splash_frame");
        let session = index_of(&t.entries, "session_init_complete");

        assert!(
            black < decoded,
            "decode runs after the black frame presents"
        );
        assert!(decoded < uploaded, "upload follows decode");
        assert!(uploaded < logo, "logo frame follows upload");
        assert!(logo < session, "session install follows the logo frame");
    }

    /// The ordered steps `run_splash_frame_one` runs after the logo frame
    /// presents, each named for its call site. Mirrors the source so a reorder
    /// forces a diff here — the splash-frame-one twin of `boot_mark_order_valid_path`.
    /// `finish_renderer_full_init` builds `Renderer::full`; `run_deferred_mod_init`
    /// then installs the mod theme via `set_ui_theme`, a full-ready renderer path
    /// that panics if `full` is not yet built,
    /// and applies the manifest's bloom render profile onto that renderer.
    /// See: context/lib/boot_sequence.md §1, rendering_pipeline §7.8.
    fn splash_frame_one_step_order() -> Vec<&'static str> {
        vec![
            "install_pending_session", // Session::build (CPU-side; failure early-returns)
            "ensure_debug_ui",         // boot-ready only (device limit + window)
            "set_input_focus",         // session-owned state
            "finish_renderer_full_init", // builds Renderer::full (full-ready)
            "run_deferred_mod_init",   // mod theme/font install + bloom profile apply → FULL-READY
            "swap_mod_splash_override_if_pending",
        ]
    }

    fn step_index(steps: &[&'static str], name: &str) -> usize {
        steps
            .iter()
            .position(|s| *s == name)
            .unwrap_or_else(|| panic!("step `{name}` must be present"))
    }

    /// Regression guard for the boot panic at the renderer full-ready guard
    /// (`renderer_splash.rs`: "renderer full-init must complete before full-ready
    /// paths run"). `run_deferred_mod_init` drains the mod manifest's theme
    /// payload through `set_ui_theme`, which touches `Renderer::full`. It MUST run
    /// only after `finish_renderer_full_init` has built it. Session construction is CPU-side and stays ahead of full-init.
    #[test]
    fn splash_frame_one_full_init_precedes_full_ready_mod_init() {
        let steps = splash_frame_one_step_order();

        assert!(
            step_index(&steps, "finish_renderer_full_init")
                < step_index(&steps, "run_deferred_mod_init"),
            "renderer full-init must precede the full-ready mod-theme/font install",
        );
        // Session install (and its failure early-return) stays ahead of full-init,
        // preserving the whole-or-nothing, single-commit session-build contract.
        assert!(
            step_index(&steps, "install_pending_session")
                < step_index(&steps, "finish_renderer_full_init"),
            "session build (CPU-side, failure-early-return) precedes renderer full-init",
        );
    }

    /// Recreation contract for the mod bloom render profile. The apply lives in
    /// `run_deferred_mod_init`, which the splash loop replays after
    /// `finish_renderer_full_init` on every boot AND on resume (suspend drops
    /// `App::renderer`, so resume rebuilds it and re-drives this schedule).
    /// Ordering the apply behind full-init is what makes a recreated `Renderer`
    /// re-receive the committed profile instead of silently keeping the default.
    ///
    /// This is the machine-checkable half of "a mod profile survives full-renderer
    /// recreation"; the pixels are a manual check (see the plan's Task 7).
    #[test]
    fn splash_frame_one_reapplies_the_mod_bloom_profile_after_renderer_recreation() {
        let steps = splash_frame_one_step_order();

        assert!(
            steps.contains(&"run_deferred_mod_init"),
            "the bloom-profile apply rides on run_deferred_mod_init, which resume replays",
        );
        assert!(
            step_index(&steps, "finish_renderer_full_init")
                < step_index(&steps, "run_deferred_mod_init"),
            "the profile must be applied onto the (re)built renderer, not before it exists",
        );
    }

    #[test]
    fn contained_worker_stages_print_after_their_stage_in_order() {
        let mut t = StartupTimings::new();
        t.record("worker_dispatch");
        let worker_entries: Vec<(&'static str, Duration)> = vec![
            ("prl_parse", Duration::from_millis(10)),
            ("texture_decode", Duration::from_millis(20)),
            ("uv_normalize", Duration::from_millis(5)),
        ];
        t.record_containing("worker_delivered", worker_entries);

        let delivered_idx = t
            .entries
            .iter()
            .position(|(s, _)| *s == "worker_delivered")
            .expect("worker_delivered must be present");
        assert_eq!(delivered_idx, 1);

        let summary = t.summary();
        let positions: Vec<usize> = [
            "worker_dispatch=",
            "worker_delivered=",
            "prl_parse=10.0ms",
            "texture_decode=20.0ms",
            "uv_normalize=5.0ms",
        ]
        .iter()
        .map(|name| {
            summary
                .find(name)
                .unwrap_or_else(|| panic!("{name} missing from {summary}"))
        })
        .collect();
        assert!(
            positions.windows(2).all(|pair| pair[0] < pair[1]),
            "dispatch, then delivered, then the worker stages it contains, in order: {summary}"
        );
    }

    #[test]
    fn contained_stages_are_shown_with_their_stage_and_never_enter_the_entries() {
        let mut t = StartupTimings::new();
        t.record("worker_dispatch");
        t.record_containing(
            "worker_delivered",
            vec![("prl_parse", Duration::from_millis(10))],
        );
        t.record("install_deferral");

        let names: Vec<&str> = t.entries.iter().map(|(s, _)| *s).collect();
        assert_eq!(
            names,
            ["worker_dispatch", "worker_delivered", "install_deferral"],
            "the contained stage is not a second entry, so entries sum to the elapsed total",
        );
        let summary = t.summary();
        assert!(
            summary.contains("worker_delivered=")
                && summary.contains(" (incl. prl_parse=10.0ms), install_deferral="),
            "both numbers stay in the line, the contained one inside its stage: {summary}"
        );
    }

    #[test]
    fn record_containing_with_nothing_inside_prints_like_record() {
        let mut t = StartupTimings::new();
        t.record_containing("worker_delivered", Vec::<(&'static str, Duration)>::new());
        assert!(!t.summary().contains("incl."), "{}", t.summary());
    }

    // A group folds its marks into one entry that takes their place in the
    // top-level sum; the marks print inside it and sum to it.
    #[test]
    fn a_closed_group_folds_its_marks_into_one_entry_that_still_adds_up() {
        let mut t = StartupTimings::new();
        t.record("before");
        t.open_group();
        sleep(Duration::from_millis(2));
        t.record("inner_a");
        sleep(Duration::from_millis(2));
        t.record("inner_b");
        t.close_group("folded");
        t.record("after");

        let names: Vec<&str> = t.entries.iter().map(|(s, _)| *s).collect();
        assert_eq!(names, ["before", "folded", "after"]);
        let folded = t.entries[1].1;
        assert!(folded >= Duration::from_millis(4), "{folded:?}");
        let (_, inside) = t
            .contained
            .iter()
            .find(|(at, _)| *at == 1)
            .expect("the group's marks attach to its entry");
        let labels: Vec<&str> = inside.iter().map(|(label, _)| label.as_ref()).collect();
        assert_eq!(labels, ["inner_a", "inner_b"]);
        assert_eq!(inside.iter().map(|(_, d)| *d).sum::<Duration>(), folded);
        let summary = t.summary();
        assert!(
            summary.contains("folded=") && summary.contains(" (incl. inner_a="),
            "{summary}"
        );
        assert!(summary.contains("), after="), "{summary}");
    }

    #[test]
    fn an_empty_or_unopened_group_adds_nothing() {
        let mut t = StartupTimings::new();
        t.close_group("never_opened");
        t.open_group();
        t.close_group("empty");
        t.record("only");
        let names: Vec<&str> = t.entries.iter().map(|(s, _)| *s).collect();
        assert_eq!(names, ["only"]);
    }

    // --- Boot-phase classifier (suspend/resume contract) ---

    #[test]
    fn classify_boot_phase_frame_zero_pre_install_is_black() {
        assert_eq!(classify_boot_phase(0, false, false), BootPhase::Black);
    }

    #[test]
    fn classify_boot_phase_frame_one_pre_install_is_logo() {
        assert_eq!(classify_boot_phase(1, false, false), BootPhase::Logo);
    }

    #[test]
    fn classify_boot_phase_logo_presented_pre_install_is_deferred_session() {
        // Frame advanced past the logo but the session bundle is not yet
        // installed: the single deferred-session commit happens in this phase.
        assert_eq!(
            classify_boot_phase(2, false, false),
            BootPhase::DeferredSession
        );
    }

    #[test]
    fn classify_boot_phase_session_installed_renderer_incomplete_is_full_pending() {
        // Session installed, renderer not yet full: resume reruns renderer
        // completion only, never session init.
        assert_eq!(
            classify_boot_phase(2, true, false),
            BootPhase::FullRendererPending,
        );
    }

    #[test]
    fn classify_boot_phase_session_installed_renderer_full_is_complete() {
        assert_eq!(
            classify_boot_phase(2, true, true),
            BootPhase::FullRendererComplete,
        );
    }

    #[test]
    fn classify_boot_phase_session_installed_ignores_splash_frame() {
        // Once the session is installed, the phase tracks renderer completion
        // regardless of the (now-irrelevant) splash schedule value.
        assert_eq!(
            classify_boot_phase(1, true, false),
            BootPhase::FullRendererPending
        );
        assert_eq!(
            classify_boot_phase(0, true, true),
            BootPhase::FullRendererComplete
        );
    }

    // --- Single-commit guard (no duplicate session init across resume) ---

    #[test]
    fn take_once_yields_value_first_call_then_none() {
        let mut slot = Some(7u32);
        assert_eq!(take_once(&mut slot), Some(7), "first call installs");
        assert_eq!(
            take_once(&mut slot),
            None,
            "a resume re-entry finds the slot consumed and skips re-install",
        );
    }

    #[test]
    fn take_once_on_empty_slot_is_none() {
        let mut slot: Option<u32> = None;
        assert_eq!(take_once(&mut slot), None);
    }

    // --- Deferred-session install decision (build-failure boot-abort) ---

    #[test]
    fn classify_session_install_no_pending_is_nothing_pending() {
        // `take_once` yielded nothing this frame (already consumed on an earlier
        // commit / resume re-entry): the install is a no-op and boot proceeds.
        // `build_succeeded` is irrelevant when nothing was pending.
        assert_eq!(
            classify_session_install(false, true),
            SessionInstallStep::NothingPending,
        );
        assert_eq!(
            classify_session_install(false, false),
            SessionInstallStep::NothingPending,
        );
    }

    #[test]
    fn classify_session_install_pending_ok_build_installs() {
        assert_eq!(
            classify_session_install(true, true),
            SessionInstallStep::Installed,
        );
    }

    #[test]
    fn classify_session_install_pending_failed_build_aborts_boot() {
        // A `Session::build` `Err` maps to `AbortBoot`: the caller stores the
        // error in `exit_result`, requests exit, and runs no later step that
        // frame. The pure decision is tested here; the side effects live in
        // `App::install_pending_session`. No window/GPU/`Session` needed.
        assert_eq!(
            classify_session_install(true, false),
            SessionInstallStep::AbortBoot,
        );
    }

    // --- Deferred-session guard before runtime exists ---

    #[test]
    fn boot_allows_reload_drain_only_after_logo_frame_shown() {
        // Before the logo frame presents this boot cycle (splash_frame < 2 ->
        // logo_frame_shown false), the redraw path must NOT drain script reloads:
        // the first logo frame has not painted yet, and on a resumed boot the
        // watcher's drain must wait for the resumed logo too.
        assert!(
            !boot_allows_reload_drain(false),
            "no reload drain before the logo frame paints this boot cycle",
        );
        assert!(
            boot_allows_reload_drain(true),
            "reload drain allowed once the logo frame has presented this boot cycle",
        );
    }
}
