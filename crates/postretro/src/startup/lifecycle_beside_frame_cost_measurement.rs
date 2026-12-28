//! Measurement helper: what frames cost while a load runs, settles and commits
//! beside a running level, and what a level's first SH compose costs on the
//! frame that first draws it. Real dev maps, the production load path, an
//! offscreen renderer at the default window's scene extent, frames 16.7 ms
//! start to start.
//!
//! A frame here holds what a load beside the level can touch: its poll, both
//! levels' camera walks, the seam policy and the fit guard's weighing, the
//! lights and fog, the streaming step, and the recorded world. It has no
//! simulation tick, script, audio, mesh, mover, particle or UI work, no display
//! resolve and no surface. It waits for its own GPU work before the next one
//! starts, so frames never overlap on the GPU as a window's can.
//!
//! Each test measures one run and prints it per phase. With
//! `POSTRETRO_FRAME_COST_OUT` set it also appends every frame, one JSON object a
//! line. `POSTRETRO_FRAME_COST_EXTENT=1920x1080` draws at that extent instead.
//! Run one at a time, in release, on a quiet machine:
//!
//! ```text
//! POSTRETRO_REQUIRE_GPU=1 POSTRETRO_FRAME_COST_MAPS=campaign-test,stress-warren-mini-glossy \
//!   cargo test --release -p postretro-engine --bin postretro-engine \
//!   frame_cost_beside_a_load -- --ignored --nocapture --test-threads=1
//! POSTRETRO_REQUIRE_GPU=1 POSTRETRO_FRAME_COST_MAPS=campaign-test \
//!   cargo test --release -p postretro-engine --bin postretro-engine \
//!   first_compose_cost -- --ignored --nocapture --test-threads=1
//! ```
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads), §12 · context/lib/boot_sequence.md §1 (Commit edge)

use std::io::Write as _;

use serde::Serialize;

use super::*;
use crate::level_load::test_support::offscreen_renderer_sized_or_skip;
use crate::render::Renderer;
use crate::render_preparation::VisibleRenderPreparation;
use crate::scene_presentation::{PresentationState, prepare_planar_mirror};
use crate::startup::presented_pose::PresentedPose;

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
/// One frame at 60 Hz.
const FRAME: Duration = Duration::from_nanos(16_666_667);
/// Frames the running level's streaming must stay still for.
const STILL_FRAMES: usize = 120;
const STEADY_FRAMES: usize = 300;
const AFTER_FRAMES: usize = 60;
/// The first compose's comparison: every row recomposed once, then this many
/// frames that compose what play composes.
const RECOMPOSE_ROUNDS: usize = 20;
const RECOMPOSE_GAP: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    /// The running level alone, its streaming still.
    Alone,
    /// The load's stages run.
    Stages,
    /// The one frame its bundle is ready on.
    Ready,
    /// Held, its settle set incomplete.
    Settling,
    /// Held, its settle set resident.
    Held,
    /// A lightmap or mask pool of the running level changes size.
    LightmapResize,
    /// Its SH pools do.
    ShResize,
    /// The one frame that commits and first draws it.
    Commit,
    /// The frames after its commit.
    After,
    /// The frame after a commit frame, made to recompose every resident SH row:
    /// the first compose's work with none of a first draw's.
    EarlyRecompose,
    /// Frames between recomposing ones, then the ones that recompose every
    /// resident row.
    Steady,
    Recompose,
    /// Both again with no pacing, so the GPU has no idle time to clock down in.
    UnpacedSteady,
    UnpacedRecompose,
}

/// One frame's costs in milliseconds, and what it did.
#[derive(Debug, Clone, Copy, Serialize)]
struct FrameCost {
    phase: Phase,
    /// From the previous frame's start: over a frame's length, the frame before
    /// ran past its slot.
    interval: f64,
    /// Starting or committing the load, on the frame that does.
    verb: f64,
    /// The retirement poll, the request drain and the load's own poll.
    poll: f64,
    /// Both levels' camera walks.
    walk: f64,
    /// The seam policy's step, the fit guard's weighing in it.
    seam: f64,
    /// That weighing alone, done once more after the frame where it can change
    /// nothing.
    weigh: Option<f64>,
    /// The running level's streaming step, every drain of it.
    running_streaming: f64,
    /// The held level's: its demand and offers, then its drains.
    beside_streaming: f64,
    /// Lights and fog, then the recorded frame up to its submit.
    draw: f64,
    /// The whole frame up to its submit.
    cpu: f64,
    /// From its submit until the GPU finished it.
    gpu: f64,
    /// SH rows its compose covered: indirect, static direct, animated direct.
    rows: [u64; 3],
    /// Clusters and blocks the running level drew without their data.
    sh_misses: u32,
    lightmap_misses: u32,
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1e3
}

struct Rig {
    app: App,
    exit: TestExit,
    started: Instant,
    paced: bool,
    /// Where the held level is seen from, if not where it would be entered.
    beside_at: Option<PresentedPose>,
    frames: Vec<FrameCost>,
}

impl Rig {
    /// The App of a dev build in Frontend, the dev mod's registry installed;
    /// `None` without an adapter.
    fn new(test: &str) -> Option<Self> {
        let extent = extent();
        let renderer = offscreen_renderer_sized_or_skip(test, extent.0, extent.1)?;
        println!(
            "{test}: {:?} at {extent:?}, GPU pass timing {:?}",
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
        Some(Self {
            app,
            exit: TestExit::default(),
            started: Instant::now(),
            paced: true,
            beside_at: None,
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

    /// One Running frame, a frame's length after the last one started or at
    /// once when that one ran over. `verb` runs after the poll. The wait spins:
    /// a timed sleep overshoots by a share of what is measured here.
    fn frame(&mut self, phase: Phase, verb: impl FnOnce(&mut App)) -> BesideLoadStep {
        while self.paced && self.started.elapsed() < FRAME {
            std::hint::spin_loop();
        }
        let start = Instant::now();
        let interval = start - self.started;
        self.started = start;
        let app = &mut self.app;

        app.poll_stage_retirements();
        app.drain_level_requests();
        assert_eq!(app.boot_state, BootState::Running);
        let step = app.poll_beside_level_load(&self.exit);
        let polled = Instant::now();
        verb(app);
        let verbed = Instant::now();

        app.presentation.script_time += interval.as_secs_f64();
        let session = app.session.as_mut().expect("a session");
        session.streaming.advance_clock(interval.as_secs_f32());
        session.scripting.scheduler.begin_frame();
        app.commit_render_extents();

        let camera = app.presented_pose().held_view(app.camera.aspect()).camera;
        {
            let ctx = script_ctx(app);
            let registry = ctx.registry.borrow();
            crate::scene_presentation::rebuild_blocked_portals(
                &mut app.presentation.blocked_portals,
                app.level.as_ref(),
                &registry,
            );
        }
        let main = VisibleRenderPreparation::for_level(
            app.level.as_ref().expect("a Running level"),
            camera.eye_position,
            camera.view_projection,
            &app.presentation.blocked_portals,
            false,
            &mut app.presentation.portal_walk_scratch,
            app.cpu_timer.gate(),
        );
        let preset = app.renderer.as_ref().unwrap().planar_reflection_preset();
        prepare_planar_mirror(
            &mut app.presentation,
            app.renderer.as_ref(),
            app.level.as_ref().expect("a Running level"),
            &camera,
            &main,
            preset,
        );
        let mut held_view = app
            .level_loads
            .held_bundle_mut()
            .map(|bundle| std::mem::take(&mut bundle.view));
        let held = held_view.as_mut().map(|held_view| {
            let level = app.held_level().expect("a held bundle");
            let pose = self
                .beside_at
                .unwrap_or_else(|| app.bundle_presented_pose(level));
            let view = pose.held_view(app.camera.aspect());
            (
                pose,
                app.held_bundle_visibility(level, held_view, &view, preset),
            )
        });
        let walked = Instant::now();
        app.step_seam_pools(main.stats.camera_cell);
        let sized = Instant::now();

        let App {
            level,
            level_loads,
            session,
            renderer,
            presentation,
            seam_pools,
            ..
        } = &mut *app;
        let (Some(session), Some(renderer)) = (session.as_mut(), renderer.as_mut()) else {
            panic!("a Running frame has a session and a renderer");
        };
        let world = level.as_ref().expect("a Running level");
        let set = renderer.active_level_set().expect("a published set");
        let mut levels = vec![LevelFrame {
            set,
            level: world,
            view: StreamingView::of(&presentation.planar_render, &main)
                .with_optional_mirror(seam_pools.at_window_size()),
            settling: false,
        }];
        // The step above may have let go of it.
        if let (Some(view), Some((_, visible)), Some(bundle)) =
            (&held_view, &held, level_loads.held_bundle())
        {
            levels.push(LevelFrame {
                set: bundle.set.expect("the held bundle's set is resident"),
                level: &bundle.world,
                view: StreamingView::of(view.planar(), visible),
                settling: true,
            });
        }
        let cpu = postretro_stage_timing::StageFrame::default();
        let frame = StreamingFrame {
            scene_time: presentation.script_time,
            cpu: &cpu,
        };
        let step_started = Instant::now();
        let streamed = session
            .streaming
            .run_level_streaming_step(renderer, frame, &levels)
            .expect("the streaming step runs");
        session
            .streaming
            .drain_sh_streaming(renderer, streamed.sh)
            .expect("SH drains");
        let running_drained = Instant::now();
        session
            .streaming
            .run_beside_streaming_step(renderer, frame, streamed.beside)
            .expect("the load beside drains");
        let beside_drained = Instant::now();
        let beside_begin = session.streaming.beside_begin();

        upload_lights_and_fog(&session.scripting.script_ctx, presentation, renderer);
        let planar_render = &presentation.planar_render;
        renderer.set_planar_reflection_view(planar_render.camera(), planar_render.visible());
        renderer.set_planar_mirror_light_reach(planar_render.mirror_light_cell_aabbs());
        let drawn = renderer.timed_frame_indirect(
            main.camera_cull(),
            &main.light_reachable_cell_mask,
            &main.reachable_cell_aabbs,
            &main.fog_reachable,
            ShSampleRegionSets {
                visible_cells: planar_render.drawn_cells(&main.visible_cells),
                fog_cells: planar_render.sample_fog_cells(&main.fog_reachable),
                movers: &[],
            },
            Some(main.stats.camera_cell),
            camera.view_projection,
            camera.eye_position,
            presentation.script_time,
            ClearColor {
                r: 0.05,
                g: 0.05,
                b: 0.08,
                a: 1.0,
            },
        );
        session
            .streaming
            .withdraw_sampled_sh(&drawn.sh_withdrawn)
            .expect("the controller takes back what the frame withdrew");
        let drawn = drawn.frame.expect("the frame records");

        let running = session.streaming.running();
        let rows = renderer.sh_residency_snapshot(set).map_or([0; 3], |sh| {
            [
                sh.indirect_compose,
                sh.static_direct_compose,
                sh.animated_direct_compose,
            ]
            .map(|pass| pass.rows_composed)
        });
        self.frames.push(FrameCost {
            phase,
            interval: ms(interval),
            verb: ms(verbed - polled),
            poll: ms(polled - start),
            walk: ms(walked - verbed),
            seam: ms(sized - walked),
            weigh: None,
            running_streaming: ms((running_drained - step_started).saturating_sub(beside_begin)),
            beside_streaming: ms(beside_begin + (beside_drained - running_drained)),
            draw: ms(drawn.submitted - beside_drained),
            cpu: ms(drawn.submitted - start),
            gpu: ms(drawn.gpu_done - drawn.submitted),
            rows,
            sh_misses: running
                .and_then(LevelStreaming::last_frame_sh_misses)
                .unwrap_or(0),
            lightmap_misses: running
                .and_then(LevelStreaming::last_frame_lightmap_misses)
                .unwrap_or(0),
        });

        app.presentation
            .portal_walk_scratch
            .recycle_cells(match main.visible_cells {
                VisibleCells::Culled(cells) => cells,
                VisibleCells::DrawAll => Vec::new(),
            });
        if let (Some(mut view), Some((pose, visible)), Some(bundle)) =
            (held_view, held, app.level_loads.held_bundle_mut())
        {
            view.recycle(visible);
            bundle.view = view;
            // The commit compares its own pose with the one settled here.
            if let Some(hold) = app.level_loads.settle_hold_mut() {
                hold.pose = Some(pose);
            }
        }
        step
    }

    fn frames(&mut self, phase: Phase, count: usize) {
        for _ in 0..count {
            self.frame(phase, |_| {});
        }
    }

    /// One frame that recomposes every resident SH row.
    fn recompose(&mut self, phase: Phase) {
        let force = |app: &mut App, force| {
            let renderer = app.renderer.as_mut().unwrap();
            renderer.set_force_full_resident_sh_compose(force);
        };
        self.frame(phase, |app| force(app, true));
        force(&mut self.app, false);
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

    fn report(&self, test: &str, maps: &str) {
        println!("{test} {maps}: ms, p50 / p95 / p99 / max");
        let mut phases: Vec<Phase> = Vec::new();
        for frame in &self.frames {
            if !phases.contains(&frame.phase) {
                phases.push(frame.phase);
            }
        }
        for phase in phases {
            let of = || self.frames.iter().filter(move |frame| frame.phase == phase);
            let column = |name: &str, read: fn(&FrameCost) -> f64| {
                let mut values: Vec<f64> = of().map(read).collect();
                values.sort_unstable_by(f64::total_cmp);
                let at = |share: f64| values[((values.len() - 1) as f64 * share).round() as usize];
                format!(
                    "{name} {:.2}/{:.2}/{:.2}/{:.2}",
                    at(0.5),
                    at(0.95),
                    at(0.99),
                    at(1.0)
                )
            };
            println!(
                "  {phase:?} x{}: {}",
                of().count(),
                [
                    column("cpu", |frame| frame.cpu),
                    column("gpu", |frame| frame.gpu),
                    column("verb", |frame| frame.verb),
                    column("poll", |frame| frame.poll),
                    column("walk", |frame| frame.walk),
                    column("seam", |frame| frame.seam),
                    column("running", |frame| frame.running_streaming),
                    column("beside", |frame| frame.beside_streaming),
                    column("draw", |frame| frame.draw),
                    column("rows", |frame| frame.rows.iter().sum::<u64>() as f64),
                    column("misses", |frame| {
                        f64::from(frame.sh_misses + frame.lightmap_misses)
                    }),
                ]
                .join(" | ")
            );
        }
        if let Some(path) = std::env::var_os("POSTRETRO_FRAME_COST_OUT") {
            let mut out = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .expect("the output opens");
            for frame in &self.frames {
                let line = serde_json::to_string(frame).expect("a frame serializes");
                writeln!(out, "{line}").expect("the output takes a line");
            }
        }
    }
}

/// The light and fog bridges' part of a Running frame, in `redraw`'s order.
fn upload_lights_and_fog(
    ctx: &postretro_entities::ScriptCtx,
    presentation: &mut PresentationState,
    renderer: &mut Renderer,
) {
    let script_time = presentation.script_time;
    let mut registry = ctx.registry.borrow_mut();
    if let Some(update) = presentation
        .light_bridge
        .update(&mut registry, script_time as f32, 0.0)
    {
        if update.has_dirty_data {
            assert!(renderer.upload_light_bridge_snapshot(
                update.lights_bytes,
                update.influence_bytes,
                update.descriptor_bytes,
                update.samples_bytes,
                update.effective_brightness,
                update.animated_window_brightness,
                update.compose_descriptor_writes,
            ));
        } else {
            renderer.set_light_effective_brightness(update.effective_brightness);
            renderer.set_animated_light_window_brightness(update.animated_window_brightness);
        }
    }
    presentation
        .fog_volume_bridge
        .tick(&mut registry, script_time);
    match presentation.fog_volume_bridge.update_volumes(&registry) {
        Some((bytes, planes, live)) => renderer.upload_fog_volumes(bytes, planes, live),
        None => renderer.upload_fog_volumes(&[], &[], 0),
    }
    renderer.set_fog_aabbs(presentation.fog_volume_bridge.active_aabbs());
    let lights = presentation
        .light_bridge
        .collect_all_as_map_lights(&registry, script_time as f32);
    renderer.upload_fog_points(presentation.fog_volume_bridge.update_points(&lights));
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
    rig.enter(&running);
    rig.run_until_still();
    rig.frames(Phase::Alone, STEADY_FRAMES);

    rig.frame(Phase::Stages, |app| {
        begin_beside(app, &beside, |_| {});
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
    rig.frame(Phase::Commit, |app| {
        commit_held(app);
    });
    println!("{}", rig.app.level_timings.summary());
    rig.frames(Phase::After, AFTER_FRAMES);
    rig.report(test, &names);
}

#[test]
#[ignore = "measurement helper; a baked dev map, release, a quiet machine"]
fn first_compose_cost() {
    let test = "first_compose_cost";
    let Some((names, cases)) = maps("campaign-test") else {
        return;
    };
    let Some(mut rig) = Rig::new(test) else {
        return;
    };
    rig.enter(&cases[0]);
    rig.frame(Phase::Commit, |_| {});
    rig.recompose(Phase::EarlyRecompose);
    rig.frames(Phase::After, AFTER_FRAMES);
    let entered = std::mem::take(&mut rig.frames);
    rig.run_until_still();
    rig.frames = entered;
    for (paced, steady, recompose) in [
        (true, Phase::Steady, Phase::Recompose),
        (false, Phase::UnpacedSteady, Phase::UnpacedRecompose),
    ] {
        rig.paced = paced;
        rig.frames(steady, STILL_FRAMES);
        for _ in 0..RECOMPOSE_ROUNDS {
            rig.recompose(recompose);
            rig.frames(steady, RECOMPOSE_GAP);
        }
    }
    rig.report(test, &names);
}
