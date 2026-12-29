//! One Running frame, offscreen: what the windowed redraw does of a load beside
//! the running level, of streaming and of drawing.
//! See: context/lib/testing_guide.md

use super::*;
use crate::runtime_movers::spawn_travel;
use crate::startup::level_loads::HeldBundle;

/// What one Running frame did.
pub(in crate::startup::lifecycle) struct RunningFrame {
    pub(super) step: BesideLoadStep,
    /// The running level's frame, drawn through cell 0 as the fixture
    /// frames are hashed.
    pub(super) hash: u64,
    /// SH clusters the frame's in-play drain installed.
    pub(super) sh_installed: usize,
    /// Its streamed SH compose submitted.
    pub(super) composed: bool,
}

/// One Running frame's load-relevant part, in `redraw`'s order: the
/// retirement poll (every boot state), the request drain, the stepper of a
/// swap under way, the beside poll the Running path runs before its input,
/// then the frame itself: its clocks advance (the simulation's time), its
/// extent commits, its pools are sized for the drawn cell and the fit guard
/// weighs, its level streaming step and SH drain run in play (not settling),
/// and it draws through the offscreen capture. `None` once the frame is not a
/// Running frame. (The windowed `redraw` itself needs an event loop and a
/// surface; this is its offscreen stand-in.)
pub(in crate::startup::lifecycle) fn running_frame(
    app: &mut App,
    exit: &TestExit,
) -> Option<RunningFrame> {
    running_frame_beside(app, exit, None)
}

/// [`running_frame_in`] cell 0.
pub(super) fn running_frame_beside(
    app: &mut App,
    exit: &TestExit,
    beside: Option<&VisibleCells>,
) -> Option<RunningFrame> {
    running_frame_in(app, exit, &VisibleCells::Culled(vec![0]), beside)
}

/// [`running_frame`] with the running level drawing `cells` from the first of
/// them, and the held bundle's level, when it streams, settling beside it on
/// `beside`'s in the same way.
pub(super) fn running_frame_in(
    app: &mut App,
    exit: &TestExit,
    cells: &VisibleCells,
    beside: Option<&VisibleCells>,
) -> Option<RunningFrame> {
    running_frame_mirrored(app, exit, cells, cells, beside)
}

/// [`running_frame_in`] with a planar mirror in view: `drawn` is `cells` and
/// what only the mirror shows, by one list where it shows no more.
pub(super) fn running_frame_mirrored(
    app: &mut App,
    exit: &TestExit,
    cells: &VisibleCells,
    drawn: &VisibleCells,
    beside: Option<&VisibleCells>,
) -> Option<RunningFrame> {
    let beside = beside.map_or(Beside::Unstreamed, Beside::On);
    running_frame_with(app, exit, cells, drawn, beside)
}

/// [`running_frame_in`] `cells`, and all play does of the level beyond a seam:
/// the frame makes the swap the last one queued or starts the load it picked, asks
/// about its seams as its ticks would leave them, and settles a held level where the
/// players would arrive.
pub(super) fn running_frame_as_played(
    app: &mut App,
    exit: &TestExit,
    cells: &VisibleCells,
) -> Option<RunningFrame> {
    running_frame_with(app, exit, cells, cells, Beside::AsPlayed)
}

/// What a frame does of the level beside the running one, past polling it.
#[derive(Clone, Copy)]
enum Beside<'a> {
    Unstreamed,
    /// It settles on these cells.
    On(&'a VisibleCells),
    AsPlayed,
}

fn running_frame_with(
    app: &mut App,
    exit: &TestExit,
    cells: &VisibleCells,
    drawn: &VisibleCells,
    beside: Beside<'_>,
) -> Option<RunningFrame> {
    app.poll_stage_retirements();
    if super::super::lifecycle_boot_state::boot_state_drains_level_requests(&app.boot_state) {
        if matches!(beside, Beside::AsPlayed) {
            app.change_levels();
        } else {
            // A test that settles the level by hand keeps a swap it queued.
            let swap_under_way = app.swap_under_way();
            app.drain_level_requests();
            app.step_level_swap(swap_under_way);
        }
    }
    if app.boot_state != BootState::Running {
        return None;
    }
    if matches!(beside, Beside::AsPlayed) {
        app.dispatch_prefetch_target();
    }
    let step = app.poll_beside_level_load(exit);
    assert_eq!(app.boot_state, BootState::Running, "the poll keeps Running");
    app.presentation.script_time += f64::from(DT);
    if let Some(session) = app.session.as_mut() {
        session.streaming.advance_clock(DT);
        session.scripting.scheduler.begin_frame();
    }
    if matches!(beside, Beside::AsPlayed) {
        let now = app.level_loads.test.evaluated_at;
        let _ = app.evaluate_seams(now.unwrap_or_else(Instant::now));
    }
    app.commit_render_extents();
    app.count_what_a_swap_drew_missing(drawn);
    app.step_seams(match cells {
        VisibleCells::Culled(cells) => cells.first().copied().unwrap_or(0),
        VisibleCells::DrawAll => 0,
    });
    if matches!(beside, Beside::AsPlayed) {
        app.settle_held_prefetch();
    }
    let cpu = postretro_stage_timing::StageFrame::default();
    let scene_time = app.presentation.script_time;
    let (Some(world), Some(session), Some(renderer)) = (
        app.level.as_ref(),
        app.session.as_mut(),
        app.renderer.as_mut(),
    ) else {
        panic!("a Running frame has a level, a session and a renderer");
    };
    let set = renderer.active_level_set().expect("a published set");
    let frame = StreamingFrame {
        scene_time,
        cpu: &cpu,
    };
    let mirror_is_optional = app.seam_pools.at_window_size();
    let level_frame = |set, level, cells, drawn, settling, movers| LevelFrame {
        set,
        level,
        view: StreamingView {
            visible_cells: drawn,
            main_visible_cells: cells,
            sh_visible_cells: drawn,
            camera_cell: match cells {
                VisibleCells::Culled(cells) => cells.first().map(|&cell| cell as usize),
                VisibleCells::DrawAll => None,
            },
            path: VisibilityPath::PrlPortal { walk_reach: 1 },
            mirror_is_optional: mirror_is_optional && !settling,
        },
        settling,
        movers,
    };
    let spawned;
    let mut levels = vec![level_frame(set, world, cells, drawn, false, &[][..])];
    if matches!(beside, Beside::AsPlayed) {
        levels.extend(app.level_loads.held().and_then(HeldBundle::settle_frame));
    }
    if let Beside::On(cells) = beside {
        let bundle = app.level_loads.held_bundle().expect("a held bundle");
        let set = bundle.set.expect("the held bundle's set is resident");
        spawned = spawn_travel(bundle.collision.spawn_state.components(), &bundle.world);
        levels.push(level_frame(
            set,
            &bundle.world,
            cells,
            cells,
            true,
            &spawned[..],
        ));
    }
    let streaming = session
        .streaming
        .run_level_streaming_step(renderer, frame, &levels)
        .expect("the in-play streaming step runs");
    let installed = |renderer: &Renderer| {
        let set = renderer.active_level_set().expect("a published set");
        let sh = renderer.sh_residency_snapshot(set);
        sh.map_or(0, |sh| sh.installed_clusters)
    };
    let before = installed(renderer);
    session
        .streaming
        .drain_sh_streaming(renderer, streaming.sh)
        .expect("SH drains");
    let sh_installed = installed(renderer).saturating_sub(before);
    session
        .streaming
        .run_beside_streaming_step(renderer, frame, streaming.beside)
        .expect("the load beside drains");
    let result = renderer.capture_frame_indirect(
        CameraCullVisibility {
            cells,
            path: VisibilityPath::PrlPortal { walk_reach: 1 },
        },
        &[],
        &[],
        &[],
        ShSampleRegionSets {
            visible_cells: cells,
            fog_cells: &[],
            movers: &[],
        },
        Some(0),
        glam::Mat4::IDENTITY,
        glam::Vec3::new(0.0, 0.0, 1.0),
        &[],
        &[],
        1.0,
        ClearColor {
            r: 0.05,
            g: 0.1,
            b: 0.2,
            a: 1.0,
        },
        crate::render::FrameScene::World(&Default::default()),
        crate::render::FirstPersonPass::Omit,
    );
    let composed = result.compose_submitted;
    let pixels = result.frame.expect("the frame records");
    let hash = pixels.iter().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    });
    Some(RunningFrame {
        step,
        hash,
        sh_installed,
        composed,
    })
}
