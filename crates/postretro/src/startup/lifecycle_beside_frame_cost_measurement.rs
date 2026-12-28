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
//! - playing a sound, there being no audio device, and the network;
//! - the overlap of two frames on the GPU: a frame waits for its own GPU work.
//!
//! It adds three things. A level held beside the running one is walked and
//! streamed for each frame, which no windowed frame does. The player is healed
//! before each frame, pinned where a run names a place, and leads to no level
//! change. CPU stage timing is on.
//!
//! Each test measures one run and prints it per phase. With
//! `POSTRETRO_FRAME_COST_OUT` set it also appends every frame, one JSON object a
//! line. `POSTRETRO_FRAME_COST_EXTENT=1920x1080` draws at that extent instead.
//! `POSTRETRO_FRAME_COST_FIRST_USE` takes first-time GPU work off the commit
//! frame (`lifecycle_first_use_cost_measurement.rs`). Any baked dev maps
//! may be named. `POSTRETRO_FRAME_COST_SEAM=horde_seam@0,0.81,0,-90,0` stands
//! the player there, in `--start-pose`'s form, in both levels, and loads the
//! second through that seam at its window's size; without it the second level
//! loads whole and is entered where play enters it. Run one at a time, in release, on a quiet machine:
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
use crate::render::Renderer;
use crate::render_preparation::VisibleRenderPreparation;
use crate::startup::presented_pose::PresentedPose;
use crate::startup::start_pose::{StartPose, parse_start_pose, place_local_pawn};
use first_use::FirstUse;
use report::{FrameCost, Phase, STAGES, ms, print_commit_stages};

#[path = "lifecycle_compose_cost_measurement.rs"]
mod compose;
#[path = "lifecycle_first_use_cost_measurement.rs"]
mod first_use;
#[path = "lifecycle_frame_report_cost_measurement.rs"]
mod report;
#[path = "lifecycle_seam_cost_measurement_tests.rs"]
mod seam_cost;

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

struct Rig {
    app: App,
    exit: TestExit,
    started: Instant,
    paced: bool,
    /// Where the player's eye stands on every frame, if not where play puts it.
    stand: Option<PresentedPose>,
    /// Where the held level is seen from, if not where it would be entered.
    beside_at: Option<PresentedPose>,
    first_use: FirstUse,
    /// The level the last frame drew.
    drew: Option<LevelSetId>,
    /// Frames whose player asked for another level.
    dropped_requests: usize,
    frames: Vec<FrameCost>,
}

/// A frame run up to its draw, and when each part of it ended.
struct ReadyFrame {
    frame: OffscreenFrame,
    held: Option<HeldWalk>,
    step: BesideLoadStep,
    interval: Duration,
    start: Instant,
    polled: Instant,
    verbed: Instant,
    held_walk: Duration,
    seam: Duration,
    /// Waiting for the writes queued by the verb, then by the rest of the frame.
    copies: [Duration; 2],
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
            exit: TestExit::default(),
            started: Instant::now(),
            paced: true,
            stand: None,
            beside_at: None,
            first_use,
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

    fn put_back(&mut self, (pose, mut view, seen): HeldWalk) {
        // The frame may have let go of the level.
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
    /// here. `finishes_copies` waits for the queued writes twice, after `verb`
    /// and again ahead of the draw.
    fn run_to_draw(&mut self, finishes_copies: bool, verb: impl FnOnce(&mut App)) -> ReadyFrame {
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
        let mut frame = OffscreenFrame::open(app);
        assert_eq!(app.boot_state, BootState::Running);
        let step = app.poll_beside_level_load(&self.exit);
        let polled = Instant::now();
        verb(app);
        let verbed = Instant::now();
        let finish = |app: &mut App| {
            if finishes_copies {
                first_use::finish_copies(app)
            } else {
                Duration::ZERO
            }
        };
        let verb_copies = finish(app);
        let draws = active_set(app);
        if draws != self.drew {
            // The commit put the player where the level is entered.
            if let Some(pose) = self.stand {
                stand_at(app, pose);
            }
            frame.follow_commit(app);
            self.drew = draws;
        }
        frame.play(app, &self.exit);

        let walk_from = Instant::now();
        let held = self.walk_held();
        let held_walk = walk_from.elapsed();
        let seam = frame.size_pools(&mut self.app);
        let walked = held.as_ref().map(|(_, view, seen)| (view, seen));
        frame.prepare(&mut self.app, walked);
        self.first_use.leave_out(&mut self.app);
        let copies = [verb_copies, finish(&mut self.app)];
        ReadyFrame {
            frame,
            held,
            step,
            interval,
            start,
            polled,
            verbed,
            held_walk,
            seam,
            copies,
        }
    }

    /// A drawn frame's end. Its stages in milliseconds, its ticks as a count.
    fn end(&mut self, frame: OffscreenFrame, held: Option<HeldWalk>) -> [f64; STAGES] {
        let values = frame.close(&mut self.app);
        if let Some(walk) = held {
            self.put_back(walk);
        }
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
        let ready = self.run_to_draw(self.first_use.finishes_copies(phase), verb);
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
        let running = app.session.as_ref().unwrap().streaming.running();
        let cost = FrameCost {
            phase,
            interval: ms(ready.interval),
            verb: ms(ready.verbed - ready.polled),
            poll: ms(ready.polled - ready.start),
            held_walk: ms(ready.held_walk),
            seam: ms(ready.seam),
            copies: ready.copies.map(ms),
            weigh: None,
            streaming: ms(streaming),
            beside_begin: ms(beside_begin),
            draw: ms(drawn.submitted - draw_from),
            cpu: ms(drawn.submitted - ready.start),
            gpu: ms(drawn.gpu_done - drawn.submitted),
            rows: composed_rows(app.renderer.as_ref().unwrap(), set),
            meshes,
            sh_misses: running
                .and_then(LevelStreaming::last_frame_sh_misses)
                .unwrap_or(0),
            lightmap_misses: running
                .and_then(LevelStreaming::last_frame_lightmap_misses)
                .unwrap_or(0),
            stages: [0.0; STAGES],
        };
        let stages = self.end(ready.frame, ready.held);
        self.frames.push(FrameCost { stages, ..cost });
        ready.step
    }

    /// One frame that draws nothing, filed nowhere.
    fn skipped_frame(&mut self) {
        let ready = self.run_to_draw(false, |_| {});
        ready.frame.skip_draw(&mut self.app);
        self.end(ready.frame, ready.held);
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

    /// Frames until the running level is settled and has installed nothing for
    /// [`STILL_FRAMES`], recorded nowhere.
    fn run_until_still(&mut self) {
        let deadline = Instant::now() + APP_LOAD_TIMEOUT;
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
            still = if settled && last == Some(installed) {
                still + 1
            } else {
                0
            };
            last = Some(installed);
        }
        self.frames.clear();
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
/// stage by the time its run keeps.
fn commit_by_stage(app: &mut App) -> Vec<(&'static str, Duration)> {
    let from = Instant::now();
    let mut run = app.begin_held_commit().expect("the held bundle commits");
    let mut times = vec![("the running level's release", from.elapsed())];
    app.level_timings.open_group();
    run.run_all(app);
    app.level_timings.close_group("commit_frame");
    times.extend_from_slice(run.stage_times());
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
    let set_build = match seam_place() {
        Some((seam, place)) => {
            println!("{test}: through {seam:?}, standing at {place:?}");
            rig.stand_body_at(place);
            SetBuild::ThroughSeam(seam)
        }
        None => SetBuild::AtOnce,
    };
    rig.run_until_still();
    rig.frames(Phase::Alone, STEADY_FRAMES);

    rig.frame(Phase::Stages, |app| {
        begin_beside_building(app, &beside, set_build, |_| {});
    });
    let begun = rig.started;
    let deadline = Instant::now() + APP_LOAD_TIMEOUT;
    while rig.frame(Phase::Stages, |_| {}) != BesideLoadStep::Held {
        assert!(
            Instant::now() < deadline,
            "never ready: {:?}",
            rig.app.level_loads
        );
    }
    rig.frames.last_mut().unwrap().phase = Phase::Ready;
    let ready = rig.started;
    let set = held_set(&rig.app);
    let mut settling = 1;
    while !rig.app.settle_answer(Some(set)).0.settled() {
        assert!(Instant::now() < deadline, "never settled");
        rig.frame(Phase::Settling, |_| {});
        settling += 1;
    }
    println!(
        "{test} {names}: stages {:.1} ms, settled {:.1} ms after ready in {settling} frames",
        ms(ready - begun),
        ms(ready.elapsed()),
    );
    rig.frames(Phase::Held, STEADY_FRAMES);
    let drawn_before = rig.first_use.drawn_before;
    if drawn_before {
        rig.draw_held_once();
        rig.frames(Phase::CatchUp, STILL_FRAMES);
    }
    let mut times = Vec::new();
    let commit = |app: &mut App| times = commit_by_stage(app);
    if drawn_before {
        rig.recompose_with(Phase::Commit, commit);
    } else {
        rig.frame(Phase::Commit, commit);
    }
    print_commit_stages(&times);
    println!("{}", rig.app.level_timings.summary());
    rig.frames_to_first_tick();
    rig.frames(Phase::After, AFTER_FRAMES);
    rig.late_draws(times.iter().map(|(_, time)| *time).sum());
    rig.print_gpu_over(Phase::Commit, Phase::After);
    rig.print_gpu_over(Phase::LateDraw, Phase::After);
    rig.print_gpu_over(Phase::Commit, Phase::LateDraw);
    for phase in [Phase::Commit, Phase::LateDraw] {
        if rig.first_use.finishes_copies(phase) {
            rig.print_copies(phase);
        }
    }
    rig.report(test, &names);
}
