//! Measurement helper: what frames cost while a load runs, settles and commits
//! beside a running level, and what an SH compose costs, a level's first or its
//! seam's cells alone. Real dev maps, the production load path, an offscreen
//! renderer at the default window's scene extent, frames 16.7 ms start to start.
//!
//! A frame here is `frame_loop::redraw`'s own stages, from its clock through its
//! input, fixed ticks, posed frame, sounds, script drain, visibility, seam step,
//! render prep and UI snapshot, to a draw with the level's meshes, movers,
//! shadows, reflections and fog (`frame_loop::offscreen_frame`).
//!
//! It still leaves out:
//! - the redraw's polls of the window, the OS's preferences and script reloads;
//! - the surface request, the present and the resolve to the display;
//! - drawing the UI's layers and the debug overlays, whose content is built;
//! - drawing particles and other billboards, which are simulated and collected,
//!   the first-person weapon, and the pose an interrupted animation fades from;
//! - sound, there being no audio device: a commit's level sounds included, which
//!   neither leave nor register; and the network;
//! - the overlap of two frames on the GPU: a frame waits for its own GPU work.
//!
//! It adds four things. Each frame owes one fixed tick, however long the last
//! one took: a rig's frame waits for its GPU work, so on real time a slow GPU
//! would add ticks to the CPU figure. The rig starts each load itself, where play
//! starts one as a player nears its seam. A level held through a seam settles on
//! that seam's cells, as in play; one loaded whole, which play never holds, is
//! walked each frame from where it is entered, and settles on what that sees.
//! The player is healed before each frame, pinned where a run names a place, and
//! leads to no level change. CPU stage timing is on.
//!
//! Each test measures one run and prints it per phase. With
//! `POSTRETRO_FRAME_COST_OUT` set it also appends every frame, one JSON object a
//! line. `POSTRETRO_FRAME_COST_EXTENT=1920x1080` draws at that extent instead.
//! `POSTRETRO_FRAME_COST_FIRST_USE` takes first-time GPU work off the commit
//! frame (`lifecycle_first_use_cost_measurement.rs`).
//! `POSTRETRO_FRAME_COST_CROSSINGS=6` commits six times in one run, from the
//! first map to the second and back by turns, and reports each crossing, then
//! each direction; [`Rig::cross`] says what a later crossing finds changed. Any
//! baked dev maps may be named.
//! `POSTRETRO_FRAME_COST_SEAM=horde_seam@0,0.81,0,-90,0` stands the player
//! there, in `--start-pose`'s form, in both levels, and loads the second
//! through that seam at its window's size; without it the second level loads
//! whole and is entered where play enters it. With a seam named,
//! `POSTRETRO_FRAME_COST_COMMIT=swap` commits by the swap and its stepper
//! (`lifecycle_swap_cost_measurement.rs`). A swap submits its commit's writes
//! early, and a frame's GPU time runs from its own submit, so what the GPU did of
//! them before it is in no figure: `POSTRETRO_FRAME_COST_FIRST_USE=copies-before`
//! waits for them and adds their time to the frame's GPU figure. Run one at a time, in release, on a
//! quiet machine:
//!
//! ```text
//! POSTRETRO_REQUIRE_GPU=1 POSTRETRO_FRAME_COST_MAPS=campaign-test,stress-warren-mini-glossy \
//!   cargo test --release -p postretro-engine --bin postretro-engine \
//!   frame_cost_beside_a_load -- --ignored --nocapture --test-threads=1
//! POSTRETRO_REQUIRE_GPU=1 POSTRETRO_FRAME_COST_MAPS=campaign-test,seam-pair-a \
//!   cargo test --release -p postretro-engine --bin postretro-engine \
//!   first_compose_cost -- --ignored --nocapture --test-threads=1
//! ```
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads), §12 · context/lib/boot_sequence.md §1 (Commit edge)

use std::sync::Mutex;

use glam::Vec3;
use postretro_entities::Transform;
use postretro_entities::components::health::HealthComponent;
use postretro_foundation::PlayerMovementComponent;
use postretro_stage_timing::{StageKind, StageSet, TimingGate};

use super::*;
use crate::app::held_bundle_view::BundleView;
use crate::cpu_timing::{CpuFrameTimer, FrameStage, StreamingStage};
use crate::frame_loop::offscreen_frame::{DrawInstead, OffscreenFrame};
use crate::level_load::test_support::offscreen_renderer_sized_or_skip;
use crate::local_eye::pawn_eye_position;
use crate::render::{LevelBuildPart, Renderer};
use crate::render_preparation::VisibleRenderPreparation;
use crate::seam_transition::{PromotionScene, SettleKey, SettleTarget};
use crate::startup::presented_pose::PresentedPose;
use crate::startup::start_pose::{StartPose, parse_start_pose, place_local_pawn};
use first_use::{After, FirstUse};
use report::{FrameCost, Phase, STAGES, UploadSpan, ms, print_commit_stages};

#[path = "lifecycle_compose_cost_measurement.rs"]
mod compose;
#[path = "lifecycle_first_use_cost_measurement.rs"]
mod first_use;
#[path = "lifecycle_frame_report_cost_measurement.rs"]
mod report;
#[path = "lifecycle_seam_cost_measurement_tests.rs"]
mod seam_cost;
#[path = "lifecycle_seam_pair_walk_tests.rs"]
mod seam_pair_walk;
#[path = "lifecycle_swap_cost_measurement.rs"]
mod swap;

/// The default window's scene extent at a scale factor of 2.
const EXTENT: (u32, u32) = (1280, 720);

/// `POSTRETRO_FRAME_COST_EXTENT`, as `1920x1080`, or the default.
fn extent() -> (u32, u32) {
    let Ok(named) = std::env::var("POSTRETRO_FRAME_COST_EXTENT") else {
        return EXTENT;
    };
    let sides = named.split_once('x').and_then(|(width, height)| {
        let side = |side: &str| side.parse().ok().filter(|&side: &u32| side > 0);
        side(width).zip(side(height))
    });
    sides.unwrap_or_else(|| panic!("POSTRETRO_FRAME_COST_EXTENT: {named:?} is not like 1920x1080"))
}

/// `POSTRETRO_FRAME_COST_SEAM`, as `seam@x,y,z,yaw_deg,pitch_deg`: a seam both
/// levels share, and where the player's body stands in it.
fn seam_place() -> Option<(Arc<str>, StartPose)> {
    let named = std::env::var("POSTRETRO_FRAME_COST_SEAM").ok()?;
    let place = named
        .split_once('@')
        .and_then(|(seam, pose)| Some((Arc::from(seam), parse_start_pose(pose)?)));
    Some(place.unwrap_or_else(|| {
        panic!("POSTRETRO_FRAME_COST_SEAM: {named:?} is not like seam@x,y,z,yaw_deg,pitch_deg")
    }))
}

/// `POSTRETRO_FRAME_COST_CROSSINGS`, or one.
fn crossings() -> u32 {
    let Ok(named) = std::env::var("POSTRETRO_FRAME_COST_CROSSINGS") else {
        return 1;
    };
    let count = named.parse().ok().filter(|&count: &u32| count > 0);
    count.unwrap_or_else(|| panic!("POSTRETRO_FRAME_COST_CROSSINGS: {named:?} is no count"))
}

/// One frame at 60 Hz.
const FRAME: Duration = Duration::from_nanos(16_666_667);
/// Frames the running level's streaming must stay still for.
const STILL_FRAMES: usize = 120;
const STEADY_FRAMES: usize = 300;
const AFTER_FRAMES: usize = 60;
/// A compose comparison: each kind of frame this many times, and this many
/// ordinary frames after each.
const RECOMPOSE_ROUNDS: usize = 20;
const RECOMPOSE_GAP: usize = 8;
const LATE_DRAWS: usize = 10;

/// The held level's walk for one frame: from where, with the view state it
/// leaves, and what it saw.
type HeldWalk = (PresentedPose, BundleView, VisibleRenderPreparation);

/// A part an upload thread ran: when it began, and when its last write was
/// submitted.
type UploadedPart = (LevelBuildPart, Instant, Option<Instant>);

/// The parts a load's upload thread ran, until a frame takes the finished ones.
#[derive(Clone, Default)]
struct UploadClock(Arc<Mutex<Vec<UploadedPart>>>);

impl UploadClock {
    fn watch(&self, inputs: &mut LevelPrepInputs) {
        let (began, done) = (Arc::clone(&self.0), Arc::clone(&self.0));
        let hooks = &mut inputs.hooks.upload_parts;
        hooks.before = Some(Arc::new(move |part| {
            began.lock().unwrap().push((part, Instant::now(), None));
        }));
        // One job runs at a time, so the part that ends is the last begun.
        hooks.after = Some(Arc::new(move |_| {
            let mut parts = done.lock().unwrap();
            parts.last_mut().expect("a part began").2 = Some(Instant::now());
        }));
    }

    fn take(&self, frame: Instant) -> Vec<UploadSpan> {
        let from = |at: Instant| match at.checked_duration_since(frame) {
            Some(after) => ms(after),
            None => -ms(frame - at),
        };
        let mut parts = self.0.lock().unwrap();
        let done = parts.extract_if(.., |(.., submitted)| submitted.is_some());
        done.filter_map(|(part, started, submitted)| {
            Some(UploadSpan {
                part,
                started: from(started),
                submitted: from(submitted?),
            })
        })
        .collect()
    }
}

struct Rig {
    app: App,
    uploads: UploadClock,
    exit: TestExit,
    started: Instant,
    paced: bool,
    /// Where the player's eye stands on every frame, if not where play puts it.
    stand: Option<PresentedPose>,
    /// Where the held level is seen from, if not where it would be entered.
    beside_at: Option<PresentedPose>,
    first_use: FirstUse,
    /// Which commit of the run frames are filed and reported under, from 1; 0
    /// in a run that counts none.
    crossing: u32,
    /// The level the last frame drew.
    drew: Option<LevelSetId>,
    /// Frames whose player asked for another level.
    dropped_requests: usize,
    frames: Vec<FrameCost>,
}

/// A frame run up to its draw, and when each part of it ended.
struct ReadyFrame {
    frame: OffscreenFrame,
    step: BesideLoadStep,
    interval: Duration,
    start: Instant,
    polled: Instant,
    verbed: Instant,
    settle: Duration,
    seam: Duration,
    /// Submitting apart from the draw, after the verb and after render prep.
    apart: [Duration; 2],
}

impl Rig {
    /// The App of a dev build in Frontend, the dev mod's registry installed;
    /// `None` without an adapter.
    fn new(test: &str) -> Option<Self> {
        let extent = extent();
        let first_use = FirstUse::from_env();
        let renderer = offscreen_renderer_sized_or_skip(test, extent.0, extent.1)?;
        println!(
            "{test}: {:?} at {extent:?}, GPU pass timing {:?}, {first_use:?}",
            renderer.capture_adapter_identity(),
            renderer.gpu_timing_support(),
        );
        let mut app = app_with(renderer, &dev_content_root());
        let ctx = script_ctx(&app);
        let mut primitives =
            postretro_scripting_core::primitives_registry::PrimitiveRegistry::new();
        crate::scripting::primitives::register_all(&mut primitives, ctx);
        // The dev mod's init registers the built-in classname handlers itself.
        app.session.as_mut().unwrap().classname_dispatch =
            crate::scripting::builtins::ClassnameDispatch::new();
        crate::coop_fixture_tests::initialize_dev_mod(&mut app, &primitives);
        app.cpu_timer = CpuFrameTimer::new(TimingGate::ON);
        first_use.set_up(&mut app);
        Some(Self {
            app,
            uploads: UploadClock::default(),
            exit: TestExit::default(),
            started: Instant::now(),
            paced: true,
            stand: None,
            beside_at: None,
            first_use,
            crossing: 0,
            drew: None,
            dropped_requests: 0,
            frames: Vec::with_capacity(4096),
        })
    }

    /// Enter `case` in the loading-screen order, up to the frame that would
    /// draw it first.
    fn enter(&mut self, case: &CommitCase) {
        use_case(&mut self.app, case, |_| {});
        request_path(&mut self.app, &case.map);
        run_to_commit(&mut self.app, &self.exit, case.label);
    }

    /// The held level's camera walk; `None` with no level held.
    fn walk_held(&mut self) -> Option<HeldWalk> {
        let app = &mut self.app;
        let mut view = std::mem::take(&mut app.level_loads.held_bundle_mut()?.view);
        let level = app.held_level().expect("a held bundle");
        let pose = self
            .beside_at
            .unwrap_or_else(|| app.bundle_presented_pose(level));
        let from = pose.held_view(app.camera.aspect());
        let preset = app.renderer.as_ref().unwrap().planar_reflection_preset();
        let seen = app.held_bundle_visibility(level, &mut view, &from, preset);
        Some((pose, view, seen))
    }

    /// Stand the player's body at `place` on every frame, and see a held level
    /// from there.
    fn stand_body_at(&mut self, place: StartPose) {
        let ctx = script_ctx(&self.app);
        let registry = ctx.registry.borrow();
        let pawn = registry.local_player_movement_pawn().expect("a player");
        let eye = pawn_eye_position(&registry, pawn, Vec3::ZERO).expect("the player has an eye");
        let body = registry.get_component::<Transform>(pawn).unwrap().position;
        let pose = PresentedPose {
            position: place.position + (eye - body),
            yaw: place.yaw,
            pitch: place.pitch,
        };
        self.stand = Some(pose);
        self.beside_at = Some(pose);
    }

    /// Turn a held level's streaming to its cells. One loaded through a seam
    /// has play's own; the pose its commit is compared with is set all the same.
    fn settle_held(&mut self) {
        let Some((pose, view, seen)) = self.walk_held_unless_through_a_seam() else {
            return;
        };
        let cells = view.planar().drawn_cells(&seen.visible_cells).clone();
        let camera_cell = seen.stats.camera_cell;
        self.put_back((pose, view, seen));
        let bundle = self.app.level_loads.held_bundle().expect("it is held");
        let settled_on = match &cells {
            VisibleCells::Culled(cells) => cells.as_slice(),
            VisibleCells::DrawAll => &[],
        };
        let target = SettleTarget {
            key: self.settle_key(0),
            camera_cell,
            promotions: PromotionScene::over(bundle, settled_on, &[]),
            cells,
        };
        if let Some(held) = self.app.level_loads.held_mut() {
            held.settle_target = Some(target);
        }
    }

    fn walk_held_unless_through_a_seam(&mut self) -> Option<HeldWalk> {
        let load = self.app.level_loads.active()?;
        let SetBuild::ThroughSeam(name) = &load.set_build else {
            return self.walk_held();
        };
        let seam = self.app.seam_stage.index_by_name(name);
        let seam = seam.expect("the running level has the seam");
        self.app.drive_held_level(&self.settle_key(seam));
        if let Some(arrivals) = self.app.mapped_arrivals(seam) {
            self.app.predict_held_promotions(&arrivals);
        }
        let pose = self
            .beside_at
            .or_else(|| Some(self.app.bundle_presented_pose(self.app.held_level()?)));
        if let Some(hold) = self.app.level_loads.settle_hold_mut() {
            hold.pose = pose;
        }
        None
    }

    /// The seam's cells alone: the player stands in it.
    fn settle_key(&self, seam: u16) -> SettleKey {
        SettleKey {
            generation: active_generation(&self.app).expect("a load is active"),
            seam,
            starts: Vec::new(),
        }
    }

    fn put_back(&mut self, (pose, mut view, seen): HeldWalk) {
        let Some(bundle) = self.app.level_loads.held_bundle_mut() else {
            return;
        };
        view.recycle(seen);
        bundle.view = view;
        // The commit compares its own pose with the one settled here.
        if let Some(hold) = self.app.level_loads.settle_hold_mut() {
            hold.pose = Some(pose);
        }
    }

    /// A Running frame up to its draw, a frame's length after the last one
    /// started or at once when that one ran over. `verb` runs after the poll.
    /// The wait spins: a timed sleep overshoots by a share of what is measured
    /// here. What the run submits apart in a frame of `phase` goes after `verb`
    /// and again ahead of the draw.
    fn run_to_draw(&mut self, phase: Phase, verb: impl FnOnce(&mut App)) -> ReadyFrame {
        heal_player(&mut self.app);
        if let Some(pose) = self.stand {
            stand_at(&mut self.app, pose);
        }
        while self.paced && self.started.elapsed() < FRAME {
            std::hint::spin_loop();
        }
        let start = Instant::now();
        let interval = start - self.started;
        self.started = start;

        let app = &mut self.app;
        let mut frame = OffscreenFrame::next_tick(app);
        assert_eq!(app.boot_state, BootState::Running);
        let step = app.poll_beside_level_load(&self.exit);
        let polled = Instant::now();
        verb(app);
        let verbed = Instant::now();
        let first_use = self.first_use;
        let after_verb = first_use.submit_apart(app, phase, After::Verb);
        let draws = active_set(app);
        if draws != self.drew {
            // The commit put the player where the level is entered.
            if let Some(pose) = self.stand {
                stand_at(app, pose);
            }
            // A swap's frame goes on by its own clock.
            if app.swap_under_way().is_none() {
                frame.follow_commit(app);
            }
            self.drew = draws;
        }
        frame.play(app, &self.exit);

        let seam = frame.size_pools(&mut self.app);
        let settle_from = Instant::now();
        self.settle_held();
        let settle = settle_from.elapsed();
        frame.prepare(&mut self.app);
        let app = &mut self.app;
        first_use.leave_out(app);
        let after_prep = first_use.submit_apart(app, phase, After::Prep);
        ReadyFrame {
            frame,
            step,
            interval,
            start,
            polled,
            verbed,
            settle,
            seam,
            apart: [after_verb, after_prep],
        }
    }

    /// A drawn frame's end. Its stages in milliseconds, its ticks as a count.
    fn end(&mut self, frame: OffscreenFrame) -> [f64; STAGES] {
        let values = frame.close(&mut self.app);
        // A player pinned in a seam or a trigger may ask to leave the level.
        if !self.app.level_requests.is_empty() {
            self.app.level_requests.clear();
            self.dropped_requests += 1;
        }
        std::array::from_fn(|index| match FrameStage::ALL[index].kind() {
            StageKind::Time => values[index] as f64 / 1e6,
            StageKind::Count | StageKind::Marker => values[index] as f64,
        })
    }

    /// One Running frame, its costs filed under `phase`. `verb` runs after the
    /// poll of the load beside the level.
    fn frame(&mut self, phase: Phase, verb: impl FnOnce(&mut App)) -> BesideLoadStep {
        self.frame_drawing(phase, DrawInstead::default(), verb)
    }

    /// [`Self::frame`], its draw reading `instead`.
    fn frame_drawing(
        &mut self,
        phase: Phase,
        instead: DrawInstead<'_>,
        verb: impl FnOnce(&mut App),
    ) -> BesideLoadStep {
        let ready = self.run_to_draw(phase, verb);
        let app = &mut self.app;
        // The running level's SH drain, all the render stage holds so far.
        let sh_drain = ready.frame.stage(FrameStage::Render);
        let drains = StreamingStage::ALL.iter().map(|stage| {
            let nested = app.cpu_timer.nested_mut();
            nested.value(stage.label()).unwrap_or(0)
        });
        let streaming = Duration::from_nanos(sh_drain + drains.sum::<u64>());
        let beside_begin = app.session.as_ref().unwrap().streaming.beside_begin();
        let meshes = app.presentation.mesh_render.instances().len();
        let draw_from = Instant::now();
        let drawn = ready.frame.draw(
            app,
            DrawInstead {
                shadow_reach: instead.shadow_reach.or(self.first_use.shadow_reach()),
                ..instead
            },
        );

        let set = active_set(app).expect("a Running level");
        let shadows = app.renderer.as_ref().unwrap().shadow_work();
        let running = app.session.as_ref().unwrap().streaming.running();
        let cost = FrameCost {
            crossing: self.crossing,
            phase,
            interval: ms(ready.interval),
            verb: ms(ready.verbed - ready.polled),
            poll: ms(ready.polled - ready.start),
            settle: ms(ready.settle),
            seam: ms(ready.seam),
            apart: ready.apart.map(ms),
            weigh: None,
            streaming: ms(streaming),
            beside_begin: ms(beside_begin),
            draw: ms(drawn.submitted - draw_from),
            cpu: ms(drawn.submitted - ready.start),
            gpu: ms(drawn.gpu_done - drawn.submitted),
            extent: extent(),
            rows: composed_rows(app.renderer.as_ref().unwrap(), set),
            meshes,
            lights_promoted: shadows.lights_promoted,
            static_shadow_maps: shadows.static_maps,
            dynamic_shadow_maps: shadows.dynamic_maps,
            live_shadow_maps: shadows.live_maps,
            shadow_world_walks: shadows.world_walks,
            sh_misses: running
                .and_then(LevelStreaming::last_frame_sh_misses)
                .unwrap_or(0),
            lightmap_misses: running
                .and_then(LevelStreaming::last_frame_lightmap_misses)
                .unwrap_or(0),
            stages: [0.0; STAGES],
            uploads: self.uploads.take(ready.start),
            passes: Vec::new(),
        };
        let renderer = self.app.renderer.as_mut().unwrap();
        let passes = renderer
            .take_timed_frame_passes()
            .expect("the GPU's pass times read back");
        let stages = self.end(ready.frame);
        self.frames.push(FrameCost {
            stages,
            passes,
            ..cost
        });
        ready.step
    }

    /// One frame that draws nothing, filed nowhere.
    fn skipped_frame(&mut self) {
        let ready = self.run_to_draw(Phase::CatchUp, |_| {});
        ready.frame.skip_draw(&mut self.app);
        self.end(ready.frame);
    }

    fn frames(&mut self, phase: Phase, count: usize) {
        for _ in 0..count {
            self.frame(phase, |_| {});
        }
    }

    /// The frames after a commit up to the first that ticks. That tick runs
    /// every NPC of the level whole; later ones run the unseen at 2 Hz.
    fn frames_to_first_tick(&mut self) {
        for _ in 0..AFTER_FRAMES {
            self.frame(Phase::FirstTick, |_| {});
            let frame = self.frames.last().expect("a frame was filed");
            if frame.stages[FrameStage::Ticks.index()] > 0.0 {
                return;
            }
        }
        panic!("the committed level never ticked");
    }

    /// Frames until the running level is settled, the one before it has left and
    /// nothing was installed for [`STILL_FRAMES`], recorded nowhere.
    fn run_until_still(&mut self) {
        let deadline = Instant::now() + APP_LOAD_TIMEOUT;
        let filed = self.frames.len();
        let (mut last, mut still) = (None, 0);
        while still < STILL_FRAMES {
            assert!(Instant::now() < deadline, "the level never went still");
            self.frame(Phase::After, |_| {});
            let set = active_set(&self.app).expect("a Running level");
            let renderer = self.app.renderer.as_ref().unwrap();
            let installed = (
                renderer
                    .sh_residency_snapshot(set)
                    .map_or(0, |sh| sh.installed_clusters),
                renderer
                    .lightmap_stream_counters(set)
                    .map_or(0, |lightmap| lightmap.installs),
            );
            let settled = self.app.settle_answer(Some(set)).0.settled();
            let left = self.app.stage_retirements.is_empty() && resident_sets(&self.app).is_empty();
            still = if settled && left && last == Some(installed) {
                still + 1
            } else {
                0
            };
            last = Some(installed);
        }
        self.frames.truncate(filed);
    }

    /// Load `into` beside the running level, settle it, commit it and report,
    /// every frame filed under [`Self::crossing`].
    ///
    /// The commit frame does the same work on every crossing one way: a new set
    /// is built, streamed and published, its sprite sheets copied again, both
    /// levels standing at their window's size where a seam joins them. What a
    /// later crossing finds changed is what `entered-before` changes: every
    /// pipeline and shader variant of either level has been used, and the
    /// allocator and the OS's file cache are warm. So read the first apart. The
    /// two levels differ, so one way's commit prices nothing of the other's.
    fn cross(
        &mut self,
        test: &str,
        [from, to]: [&str; 2],
        into: &CommitCase,
        seam: Option<Arc<str>>,
    ) {
        let crossing = self.crossing;
        self.run_until_still();
        self.frames(Phase::Alone, STEADY_FRAMES);

        let swaps_through = seam.clone().filter(|_| swap::commits_by_swap());
        let set_build = seam.map_or(SetBuild::AtOnce, SetBuild::ThroughSeam);
        let uploads = self.uploads.clone();
        self.frame(Phase::Stages, |app| {
            begin_beside_building(app, into, set_build, move |inputs| uploads.watch(inputs));
        });
        let begun = self.started;
        let deadline = Instant::now() + APP_LOAD_TIMEOUT;
        while self.frame(Phase::Stages, |_| {}) != BesideLoadStep::Held {
            assert!(
                Instant::now() < deadline,
                "never ready: {:?}",
                self.app.level_loads
            );
        }
        self.frames.last_mut().unwrap().phase = Phase::Ready;
        let ready = self.started;
        let set = held_set(&self.app);
        let mut settling = 1;
        while !self.app.settle_answer(Some(set)).0.settled() {
            assert!(Instant::now() < deadline, "never settled");
            self.frame(Phase::Settling, |_| {});
            settling += 1;
        }
        println!(
            "{test} crossing {crossing}, {from} to {to}: stages {:.1} ms, settled {:.1} ms after \
             ready in {settling} frames",
            ms(ready - begun),
            ms(ready.elapsed()),
        );
        self.frames(Phase::Held, STEADY_FRAMES);
        if let Some(seam) = swaps_through {
            self.swap(test, &seam);
            self.frames(Phase::After, AFTER_FRAMES);
            self.print_gpu_over(Phase::Commit, Phase::Held);
            self.print_shadows(Phase::Commit);
            self.report(test, &format!("{from} to {to}"));
            return;
        }
        let FirstUse {
            drawn_before,
            no_sprites,
            ..
        } = self.first_use;
        if drawn_before {
            self.draw_held_once();
            self.frames(Phase::CatchUp, STILL_FRAMES);
        }
        let mut times = Vec::new();
        self.frame(Phase::Commit, |app| {
            times = commit_by_stage(app, !no_sprites);
        });
        print_commit_stages(&times);
        println!("{}", self.app.level_timings.summary());
        self.frames_to_first_tick();
        self.frames(Phase::After, AFTER_FRAMES);
        self.late_draws(times.iter().map(|(_, time)| *time).sum());
        self.print_gpu_over(Phase::Commit, Phase::After);
        self.print_gpu_over(Phase::LateDraw, Phase::After);
        self.print_gpu_over(Phase::Commit, Phase::LateDraw);
        self.print_shadows(Phase::Commit);
        for phase in [Phase::Commit, Phase::LateDraw] {
            if let Some(what) = self.first_use.apart_in(phase) {
                self.print_apart(phase, what);
            }
        }
        self.report(test, &format!("{from} to {to}"));
    }
}

/// SH rows `set`'s last compose covered: indirect, static direct, animated
/// direct.
fn composed_rows(renderer: &Renderer, set: LevelSetId) -> [u64; 3] {
    renderer.sh_residency_snapshot(set).map_or([0; 3], |sh| {
        [
            sh.indirect_compose,
            sh.static_direct_compose,
            sh.animated_direct_compose,
        ]
        .map(|pass| pass.rows_composed)
    })
}

/// Give the player full health, so no enemy ends the run.
fn heal_player(app: &mut App) {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let Some(pawn) = registry.local_player_movement_pawn() else {
        return;
    };
    let hurt = registry
        .get_component::<HealthComponent>(pawn)
        .ok()
        .filter(|health| health.current < health.max)
        .cloned();
    if let Some(mut health) = hurt {
        health.set_current_absolute(health.max);
        registry
            .set_component(pawn, health)
            .expect("the player has health");
    }
}

/// Put the player's eye at `pose`, at rest, and the camera with it. With no
/// player only the camera moves.
fn stand_at(app: &mut App, pose: PresentedPose) {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    if let Some(pawn) = registry.local_player_movement_pawn() {
        let eye = pawn_eye_position(&registry, pawn, Vec3::ZERO).expect("the player has an eye");
        let body = registry.get_component::<Transform>(pawn).unwrap().position;
        let start = StartPose {
            position: pose.position - (eye - body),
            yaw: pose.yaw,
            pitch: pose.pitch,
        };
        assert!(place_local_pawn(&mut registry, start));
        let movement = registry.get_component::<PlayerMovementComponent>(pawn);
        let mut movement = movement.unwrap().clone();
        movement.velocity = Vec3::ZERO;
        registry.set_component(pawn, movement).unwrap();
    }
    drop(registry);
    app.hold_camera_at(pose);
}

/// [`commit_held`], timed: the running level's release, then every commit
/// stage by the time its run keeps, last what stood in for one left out.
fn commit_by_stage(app: &mut App, sprites: bool) -> Vec<(&'static str, Duration)> {
    let from = Instant::now();
    let mut run = app.begin_held_commit().expect("the held bundle commits");
    let mut times = vec![("the running level's release", from.elapsed())];
    app.level_timings.open_group();
    let stood_in = if sprites {
        run.run_all(app);
        None
    } else {
        Some(first_use::run_without_sprites(&mut run, app))
    };
    app.level_timings.close_group("commit_frame");
    times.extend_from_slice(run.stage_times());
    times.extend(stood_in);
    times
}

fn dev_map(name: &str) -> Option<CommitCase> {
    let map = dev_content_root().join("maps").join(format!("{name}.prl"));
    if !map.exists() {
        eprintln!("skipped: {name} is not baked");
        return None;
    }
    Some(CommitCase {
        label: "dev map",
        map,
        prm_root: dev_prm_root(),
        content_root: dev_content_root(),
        edit_world: None,
        edit_hand_out: None,
        models: &[],
        frame: false,
        _keep: Box::new(()),
    })
}

/// The maps `POSTRETRO_FRAME_COST_MAPS` names, or `default`; `None` when one is
/// not baked.
fn maps(default: &str) -> Option<(String, Vec<CommitCase>)> {
    let names = std::env::var("POSTRETRO_FRAME_COST_MAPS").unwrap_or_else(|_| default.to_owned());
    let cases = names.split(',').map(dev_map).collect::<Option<_>>()?;
    Some((names, cases))
}

#[test]
#[ignore = "measurement helper; two baked dev maps, release, a quiet machine"]
fn frame_cost_beside_a_load() {
    let test = "frame_cost_beside_a_load";
    let Some((names, cases)) = maps("seam-pair-a,seam-pair-b") else {
        return;
    };
    let [running, beside] = cases.try_into().unwrap_or_else(|_| panic!("two maps"));
    let Some(mut rig) = Rig::new(test) else {
        return;
    };
    if rig.first_use.entered_before {
        rig.enter(&beside);
        rig.run_until_still();
    }
    rig.enter(&running);
    let seam = seam_place().map(|(seam, place)| {
        println!("{test}: through {seam:?}, standing at {place:?}");
        rig.stand_body_at(place);
        seam
    });
    let names: Vec<&str> = names.split(',').collect();
    let crossings = crossings();
    for crossing in 1..=crossings {
        let there = crossing % 2 == 1;
        let (into, from_to) = if there {
            (&beside, [names[0], names[1]])
        } else {
            (&running, [names[1], names[0]])
        };
        rig.crossing = crossing;
        rig.cross(test, from_to, into, seam.clone());
    }
    if crossings > 1 {
        rig.print_crossings(test, [names[0], names[1]]);
    }
}
