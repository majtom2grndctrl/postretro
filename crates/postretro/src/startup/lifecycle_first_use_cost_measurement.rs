//! What a level's first frame does on the GPU for the first time, taken off its
//! commit frame one cause at a time. The Mac's adapter times no pass, so a
//! cause is priced by running without it and reading the difference.
//!
//! `POSTRETRO_FRAME_COST_FIRST_USE` names the causes, comma-separated. Read how
//! far the commit frame's GPU time stands over the frames after it, and compare
//! that with a run that names none:
//!
//! - `no-meshes`, `no-shadows`, `no-reflections`, `no-fog` leave the work out of
//!   every frame, so its ordinary cost goes from both sides and only its first
//!   use is left in the difference.
//!   - `no-meshes` draws no skinned model or model ghost. A baked light with no
//!     mesh near it casts no live shadow, so some shadow maps go too.
//!   - `no-shadows` lets no light reach a cell, so none casts: no shadow map is
//!     drawn (`DynamicDepthCache`, `PromotedDepthCache`, `record_spot_shadow_depth`,
//!     `record_cube_shadow_depth`). The scene still shades those lights, and a
//!     baked light that would have been lit live stays in the composed SH.
//!     A light the map gives no reach to is never culled and still casts.
//!   - `no-reflections` runs at the Off tier: no probe sums, no mirror, no
//!     screen-space march, and no target for the publish to build
//!     (`sync_glossy_target`, `record_reflection_probe_sums`). A mirror's cells
//!     ask for no data either, so fewer SH rows may compose.
//!   - `no-fog` gives the fog no volume. Its lights and its cells stay.
//! - `drawn-before` draws the held level once while it is held, then goes back.
//!   Its textures, buffers and targets have been touched, and wgpu has cleared
//!   what it clears late. Its rows compose in that draw, so the commit frame is
//!   made to compose every resident row again: compare the rows. The publish
//!   still builds glossy targets and starts every shadow cache cold, the early
//!   draw has no mesh, mover or fog, and a driver may drop from memory what
//!   sat undrawn since. [`Rig::draw_held_once`] says what stays changed.
//! - `copies-before` finishes the queued writes apart, so the draw's GPU time
//!   holds none of them. The commit frame submits and waits twice:
//!   - after the commit: its installs' and its publish's writes. Without the
//!     switch these go out ahead of the streaming step's first submit, or of the
//!     draw where that step submits nothing.
//!   - after render prep: both levels' streamed slices, which the step submits
//!     itself, and what prep staged.
//!
//!   What the draw stages as it records stays in it: uniforms, light records,
//!   mesh palettes, fog, mover depth tiles. The waits are printed on their own
//!   and stay in the frame's CPU time.
//!
//!   How it misleads: a wait is longer than its copies, by a submit's round trip
//!   and by any earlier work the GPU had not finished. A copy is also the first
//!   touch of what it fills, so part of what `drawn-before` takes off moves here
//!   too. The copies wake the GPU, so the draw finds it less clocked down. An
//!   ordinary frame's own copies leave the draw as well. The late draws wait at
//!   the same two places, so read the commit over them and not over the frames
//!   after it. The next frame owes the waits as game time and may tick more.
//! - `submit-early` submits right after the commit on the renderer's own queue
//!   and does not wait: what a fix would do. The commit's copies start there and
//!   run while the CPU prepares the draw, so a gain may be theirs or the wake's.
//!   Copies unfinished when the draw is submitted still count in its GPU time.
//! - `no-sprites` commits without its sprite stages, so it copies no sheet. The
//!   CPU spins for [`SPRITE_STAGE`] instead, its own line among the commit's
//!   stages, so the GPU sits idle as long. That length is the horde and stress
//!   pairs'; another pair's must be read from a run without the switch. The
//!   level then has no sprite collection, so its particles are simulated and not
//!   collected, which takes a little CPU off its later frames.
//! - `entered-before` enters the held map on a loading screen before the running
//!   one, so its pipelines and shader variants have all been used. It also
//!   leaves the allocator, the OS's file cache and any kept model warm.
//!
//! `copies-before` and `submit-early` go one at a time. Each acts on the late
//! draws as on the commit frame. With `no-sprites` neither has a copy to send,
//! so it only wakes the GPU.
//!
//! The first compose cannot be left out: a row that has never composed must
//! compose on the frame that first may sample it. `first_compose_cost` prices
//! it. [`Phase::LateDraw`] prices the GPU slowing down while a long commit keeps
//! it idle: it draws an ordinary frame as late as the commit frame did.
//! See: context/lib/rendering_pipeline.md §4, §7

use glam::Vec3;
use postretro_renderer::{PreviousLevelSet, TinyWork};

use super::*;
use crate::frame_loop::offscreen_frame::CLEAR;
use crate::startup::lifecycle::lifecycle_commit_run::StageRun;

/// A box no light reaches: with it for every reachable cell, none may cast.
const NOWHERE: &[(Vec3, Vec3)] = &[(Vec3::splat(-2.0e6), Vec3::splat(-1.0e6))];

/// What the horde and stress pairs' sprite stages take of a commit's CPU.
const SPRITE_STAGE: Duration = Duration::from_millis(9);

/// The causes a run takes off its commit frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct FirstUse {
    no_meshes: bool,
    no_shadows: bool,
    no_reflections: bool,
    no_fog: bool,
    pub(super) drawn_before: bool,
    pub(super) entered_before: bool,
    copies_before: bool,
    submit_early: bool,
    pub(super) no_sprites: bool,
}

/// Where a frame may submit apart from its draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum After {
    /// The commit, or whatever else the frame ran there.
    Verb,
    /// Render prep, ahead of the draw.
    Prep,
}

/// What a run needs on the GPU to submit apart from its draws.
#[derive(Default)]
pub(super) struct Apart {
    early: Option<TinyWork>,
}

impl FirstUse {
    pub(super) fn from_env() -> Self {
        let mut causes = Self::default();
        let named = std::env::var("POSTRETRO_FRAME_COST_FIRST_USE").unwrap_or_default();
        for cause in named.split(',').filter(|cause| !cause.is_empty()) {
            let named = match cause {
                "no-meshes" => &mut causes.no_meshes,
                "no-shadows" => &mut causes.no_shadows,
                "no-reflections" => &mut causes.no_reflections,
                "no-fog" => &mut causes.no_fog,
                "drawn-before" => &mut causes.drawn_before,
                "entered-before" => &mut causes.entered_before,
                "copies-before" => &mut causes.copies_before,
                "submit-early" => &mut causes.submit_early,
                "no-sprites" => &mut causes.no_sprites,
                other => panic!("POSTRETRO_FRAME_COST_FIRST_USE: {other:?} is no cause"),
            };
            *named = true;
        }
        assert!(
            !(causes.copies_before && causes.submit_early),
            "POSTRETRO_FRAME_COST_FIRST_USE: {named:?} submits apart in two ways"
        );
        causes
    }

    /// Before any level loads.
    pub(super) fn set_up(self, app: &mut App) -> Apart {
        if self.no_reflections {
            // The tier a load is dispatched at and one its install applies again.
            let off = crate::options::ReflectionQuality::Off;
            app.session
                .as_mut()
                .unwrap()
                .player_options
                .reflection_quality = off;
            app.apply_player_reflection_quality(off);
        }
        let renderer = app.renderer.as_ref().expect("the rig has a renderer");
        Apart {
            early: self.submit_early.then(|| renderer.tiny_work()),
        }
    }

    /// Between a frame's render prep and its draw.
    pub(super) fn leave_out(self, app: &mut App) {
        let renderer = app.renderer.as_mut().expect("a Running frame draws");
        if self.no_meshes {
            renderer.set_mesh_draws(&[]);
            renderer.set_ghost_mesh_draws(&[]);
        }
        if self.no_fog {
            renderer.upload_fog_volumes(&[], &[], 0);
        }
        if self.no_shadows {
            renderer.set_planar_mirror_light_reach(&[]);
        }
    }

    pub(super) fn shadow_reach(self) -> Option<&'static [(Vec3, Vec3)]> {
        self.no_shadows.then_some(NOWHERE)
    }

    /// What `phase`'s frames do apart from their draw, for a printed line.
    pub(super) fn apart_in(self, phase: Phase) -> Option<&'static str> {
        if !matches!(phase, Phase::Commit | Phase::LateDraw) {
            return None;
        }
        [
            (self.copies_before, "waited for the queued writes"),
            (self.submit_early, "submitted early, no wait"),
        ]
        .into_iter()
        .find_map(|(named, what)| named.then_some(what))
    }
}

impl Apart {
    /// Do what `causes` names at this place in a frame of `phase`; how long it
    /// held the CPU.
    pub(super) fn submit(
        &self,
        causes: FirstUse,
        app: &mut App,
        phase: Phase,
        after: After,
    ) -> Duration {
        if causes.apart_in(phase).is_none() {
            return Duration::ZERO;
        }
        let renderer = app.renderer.as_mut().expect("a Running frame draws");
        if causes.copies_before {
            return renderer
                .finish_queued_writes()
                .expect("the GPU finishes the queued writes");
        }
        match &self.early {
            Some(work) if after == After::Verb => renderer.submit_early(work),
            _ => Duration::ZERO,
        }
    }
}

/// Every commit stage left in `run` but those that register sprite collections;
/// the CPU is held for the first of them. What stood in, and how long it took.
pub(super) fn run_without_sprites(run: &mut StageRun, app: &mut App) -> (&'static str, Duration) {
    run.run_to(app, "sprite_collections");
    run.skip_next();
    let from = Instant::now();
    spin(SPRITE_STAGE);
    let stood_in = from.elapsed();
    run.run_to(app, "level_load_sprites");
    run.skip_next();
    run.run_all(app);
    ("nothing, in the sprite stages' place", stood_in)
}

fn spin(length: Duration) {
    let from = Instant::now();
    while from.elapsed() < length {
        std::hint::spin_loop();
    }
}

impl Rig {
    /// Draw the held level once from where it is seen, and publish the running
    /// one again.
    ///
    /// Put back: the held level's promoted lights and its fog's last sight. Not
    /// touched: either level's streaming sets, the seam pools, which only a
    /// frame's own step sizes, and the kept models.
    ///
    /// Still changed for the running level: its shadow slots, shadow caches and
    /// glossy targets start again, so frames must follow before it is measured.
    /// Still changed for the held one: its rows are composed, its light records
    /// are uploaded, its own samplers have joined the renderer's, and the
    /// allocator has served its glossy targets once.
    pub(super) fn draw_held_once(&mut self) {
        let running = active_set(&self.app).expect("a Running level");
        let held = held_set(&self.app);
        let (pose, view, seen) = self.walk_held().expect("a held bundle");
        let camera = pose.held_view(self.app.camera.aspect()).camera;
        let planar = view.planar();
        let scene_time = self.app.presentation.script_time;
        let renderer = self.app.renderer.as_mut().unwrap();
        let kept = renderer.publish_level_set(held, PreviousLevelSet::KeepResident);
        assert_eq!(kept, Some(running));
        renderer.set_planar_reflection_view(planar.camera(), planar.visible());
        let drawn = renderer.timed_frame_indirect(
            seen.camera_cull(),
            &seen.light_reachable_cell_mask,
            &seen.reachable_cell_aabbs,
            &seen.fog_reachable,
            ShSampleRegionSets {
                visible_cells: planar.drawn_cells(&seen.visible_cells),
                fog_cells: planar.sample_fog_cells(&seen.fog_reachable),
                movers: &[],
            },
            Some(seen.stats.camera_cell),
            camera.view_projection,
            camera.eye_position,
            scene_time,
            CLEAR,
        );
        assert!(drawn.sh_withdrawn.is_empty(), "its compose records");
        let drawn = drawn.frame.expect("the held level draws");
        println!(
            "  the held level drawn before its commit: GPU {:.2} ms, SH rows {:?}",
            ms(drawn.gpu_done - drawn.submitted),
            composed_rows(renderer, held),
        );
        println!(
            "    kept from that draw: its composed rows, light records and samplers, and memory \
             its glossy targets used"
        );
        renderer.drop_view_history();
        let kept = renderer.publish_level_set(running, PreviousLevelSet::KeepResident);
        assert_eq!(kept, Some(held));
        self.put_back((pose, view, seen));
    }

    /// Frames that commit nothing, each keeping the GPU idle for `idle` before
    /// its draw.
    pub(super) fn late_draws(&mut self, idle: Duration) {
        for _ in 0..LATE_DRAWS {
            self.frame(Phase::LateDraw, |_| spin(idle));
            self.frames(Phase::CatchUp, RECOMPOSE_GAP);
        }
    }
}
