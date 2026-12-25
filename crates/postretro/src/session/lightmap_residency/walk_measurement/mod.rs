//! Measurement harness: streamed lightmap residency walks over a real PRL.
//! See: context/lib/experimental_spikes.md · context/lib/rendering_pipeline.md §4

// Drives the real runtime path over the dry run's seeded camera walks: the
// lightmap session inside the level's streaming load, whose issuer reads real block
// pairs through the level's manifest. The real `LightmapPoolModel` plans each
// drain (see `pool_mirror`) without GPU work. Visibility is the runtime
// portal walk from a jittered eye in each step's cell. SH streams beside the
// lightmap only with `POSTRETRO_LIGHTMAP_WALK_SH=on` (`sh_walk`).
//
// Time model: the camera dwells in each walk cell for the frames it takes to
// reach the next cell's centre at `RUN_SPEED` m/s at 60 Hz, turning 90° per
// frame at a fixed pitch. Paths and eyes are seeded, so frame i is the same
// pose in every run, mode and build over one cell layout. Route generation
// (walks, the eye stream, exact routes) lives in the `postretro-camera-route`
// crate, not in the old `paths.rs` / `walk.rs` here.
//
// Read modes (`POSTRETRO_LIGHTMAP_WALK_READS`):
// - `realtime` (default): one drain per frame; a frame with reads in flight
//   sleeps to its 16.7 ms deadline, so misses race disk reads. The pool
//   mirror retires a grown-out generation per drain call.
// - `completed`: the residency gate's mode (O17, O29). Every read in flight
//   completes before each of the frame's two drains, so the reads issued in
//   drain 0 land in drain 1; no wall clock is involved. Reads held back by
//   the 32-permit cap or the in-hand byte cap are issued in drain 1 instead,
//   and land next frame, or are dropped if their block has left demand.
//   Misses are counted once per drawn block, after the last drain, and
//   retirement advances once per frame.
//
// After the last drain a drawn, non-resident block counts as deferred behind
// a retiring generation when the frame's latest drain that carried it
// deferred it, and as left behind by admission otherwise, undemanded
// included. The mirror's pool has no device limit, so every deferral is
// behind a retiring generation (O18).
// A play drain's batch lands one drain after it is asked for
// (`BATCH_LANDING_DRAINS`), the soonest the renderer's stream can land it, so
// a pair is a left-behind block for at least the drain that placed it.
//
// Run from the workspace root (debug is fine; the heavy part is the walk):
//
//   POSTRETRO_LIGHTMAP_WALK_PRL=$PWD/content/dev/maps/campaign-test.prl \
//     cargo test -p postretro-engine --bin postretro-engine lightmap_residency_walks_from_prl \
//     -- --ignored --nocapture
//
// Optional: `POSTRETRO_LIGHTMAP_WALK_STEPS` (default 2000),
// `POSTRETRO_LIGHTMAP_WALK_RUNS` = `default` | `all` (default `all`: the
// default levers, then the pools at the bound with no margin, then the lead
// sweep). A run with no size passed takes each pool's first generation from
// the level's id 58, as the runtime does.
// `POSTRETRO_LIGHTMAP_WALK_POOL_LAYERS` replaces every run with one per entry
// at the default lead: comma-separated `LIGHTMAP/MASK` layer counts (`levers`),
// either left out to size that pool from id 58 (`34/15,30,/15`), or `bound` for
// both pools at id 58 with no margin. A walk also draws cells its camera cell's
// set does not hold, which the bound leaves out, so a real walk at `bound` can
// grow where a walk of mandatory demand alone cannot.
// `POSTRETRO_LIGHTMAP_WALK_DRAIN_CAP` (MiB, a positive decimal: `4`, `16`,
// `0.5`) replaces the play drain cap in every walk run (not the bake-gap
// replay in `world_poses`, which runs at production levers) through the seam
// the dev-tools slider sets; the spawn step admits at this cap, and the walk
// has no settling (production settling keeps its own budget). The lightmap
// in-hand caps stay at production unless the next lever sets them. Zero,
// negatives and non-numbers are refused by name. A capped run's label and
// `walk-result` line (`drain_cap_mib`, null when unset) carry the cap.
// `POSTRETRO_LIGHTMAP_WALK_IN_HAND_CAP` (MiB, the same form and refusals)
// replaces the lightmap controller's in-hand pair byte total in every walk run
// (not the bake-gap replay, as above); the band cap is half of it, as in
// production. The label and `walk-result` line (`in_hand_cap_mib`, null when unset) carry it. It has no dev-tools slider.
// `POSTRETRO_LIGHTMAP_WALK_SLICE_COUNT` (a positive whole count; zero,
// non-numbers and overflow refused by name) pins the target units a play
// drain's slice carries in every walk run (not the bake-gap replay), in place
// of the size production measures; settling still sends every unit. The label
// and `walk-result` line (`slice_count`, null when unset) carry it. Unpinned,
// the controller sizes slices from the mirror's applied-unit price, the
// slower target's cost in process (`levers::WALK_NS_PER_TARGET_UNIT`): a
// slice starts at 256 and grows as the estimate falls to that price.
// `POSTRETRO_LIGHTMAP_WALK_PRICE_SCALE` (a positive factor) multiplies every
// price the walk charges, each budget unit's and each applied target unit's;
// the budget's time stays. The label and `walk-result` line (`price_scale`,
// null when unset) carry it.
// `tools/lightmap_walk_sweep.py` runs this test once per value of one lever
// and tabulates late block-frames outside the stream wait with their median
// and range: the walk repeats exactly but is chaotic in its levers, so judge a
// hypothesis on a spread of values, not one run.
// Drain budget (P37): the completed-reads walk pins a fixed-cost clock by
// default (`levers::PINNED_DRAIN_BUDGET`, each budget unit at a measured
// price), so its budget cuts and two runs place and cut the same pairs every
// drain: coverage mode, whose count gates nothing. Measurement mode
// (`measure`, `levers::MEASURE_DRAIN_BUDGET`) prices each unit at the slower
// target's measured cost under the renderer's real time budget; judge it as
// the median of a sweep over `POSTRETRO_LIGHTMAP_WALK_PRICE_SCALE` (e.g.
// 0.9,0.95,1,1.05,1.1). The real-time walk races disk reads and runs lifted.
// Levers: `POSTRETRO_LIGHTMAP_WALK_DRAIN_BUDGET` = `pinned` | `measure` |
// `lifted`,
// `POSTRETRO_LIGHTMAP_WALK_UNIT_NS` (six prices,
// `waiters,cut,placement,room,band,clear`) and
// `POSTRETRO_LIGHTMAP_WALK_BUDGET_US`: over the pinned or measure clock each
// replaces its half alone; over the real-time default they go together; named
// `lifted`, neither is accepted; `POSTRETRO_LIGHTMAP_WALK_STEP_ORDER` =
// `pairs-first` | `room-first`.
// A priced run's label names its clock. `repeat_tests` runs it twice.
// Leave `POSTRETRO_LIGHTMAP_STREAMING` unset or `stream`. Camera:
// `POSTRETRO_LIGHTMAP_WALK_HFOV` (degrees, default 100),
// `POSTRETRO_LIGHTMAP_WALK_ASPECT` (`W:H`, default `16:9`; horizontal FOV
// stays fixed) and `POSTRETRO_LIGHTMAP_WALK_PITCH` (degrees, up positive,
// default 0). `POSTRETRO_LIGHTMAP_WALK_PLANAR=1` runs the play frame's planar
// mirror step each frame and streams main visible ∪ the mirror's drawable
// visible cells (`mirror`).
//
// Bake gap with planar on (§4): on a water map, run planar off with
// `POSTRETRO_LIGHTMAP_WALK_TRIP_RECORD_OUT`, then planar on with the same
// modes and `..._TRIP_RECORD_IN`; the planar flag stays out of the run label,
// so the pair splits and prints the deferred-block verdict. That same-partition
// pairing compares block counts because the cell layout matches; across
// partitions use `world_poses`, whose unit is deferred texel area.
//
// Drain-budget tallies (`budget_tallies`, `drain_tally`), the spawn step's
// apart, since it admits a level-entry burst at the play cap that
// production settles at its own: the lightmap controller's late block-frames
// by cause, asserted to sum to its drawn-not-resident count, beside the
// walk-vs-controller gap lines (both asserted 0, research P9); SH's late
// cluster-frames by cause, classified every frame at drain 0's target update,
// beside its episode buckets; and per drain, the decoded bytes admitted per resource,
// the largest drains, and same-class cuts (a cut admitting one resource and
// leaving a same-class item of the other).
//
// Decode and pool comparisons (lightmap-compact-storage): every run reports an
// order-independent hash of every uploaded payload (`payload_hash`), the
// issuer's busy p95/max per physical read (`busy_stats`) and the per-drain
// uploaded-byte max. `POSTRETRO_LIGHTMAP_WALK_SH=on` streams the level's
// cluster SH beside the lightmap through one issuer and one drain budget, and
// reports late SH chunks (`sh_walk`). `POSTRETRO_LIGHTMAP_WALK_CORES=1|2|N`
// sizes every pool the walk spawns for that many cores (`cores`); default is
// this machine. Each run also prints one `walk-result {json}` line, appended
// to `POSTRETRO_LIGHTMAP_WALK_RESULTS_OUT` when set, labelled by
// `POSTRETRO_LIGHTMAP_WALK_TAG` (`results`). One invocation is one cell of the
// matrix over reads × SH × cores, covering both walks; run realtime cells three
// times, interleaved, and take medians from the results file.
//
// Residency gate, per projection and pitch: run the pre-change build with
// `POSTRETRO_LIGHTMAP_WALK_READS=completed` and
// `POSTRETRO_LIGHTMAP_WALK_TRIP_RECORD_OUT=<file>`, which writes each run's
// per-frame trip record; then the rect build, on its own bake, with the same
// modes and `POSTRETRO_LIGHTMAP_WALK_TRIP_RECORD_IN=<file>`. The rect run
// splits its frames by the recorded trips (O28, O38) and prints both builds'
// totals in and outside the gate. A pair whose poses or locate mismatches
// differ, or that read the same id 51 under different walk epochs, prints
// INVALID and no verdict (O14). Each run also prints the bake it read. A run's
// split against its own record prints totals only; the verdict is the paired
// split's.
//
// A change to the cell partition breaks that pairing: paths and eyes derive
// from cell ids. `world_poses` records the walks' frames in world space,
// replays them in the other build, and compares deferred texel area.

mod baked_set;
mod budget_tallies;
mod busy_stats;
mod completed_reads;
mod cores;
mod drain_tally;
mod frame_driver;
mod install_timing;
pub(crate) mod levers;
mod mirror;
mod modes;
mod payload_hash;
mod pool_mirror;
#[cfg(test)]
mod pool_sizing_tests;
#[cfg(test)]
mod repeat_tests;
mod report;
mod results;
#[cfg(test)]
mod route_file_tests;
mod sh_walk;
#[cfg(test)]
mod tests;
mod trip_record;
mod world_poses;

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_level_format::SectionId;
use postretro_level_loader::{LevelWorld, PrlReadCounters};
use postretro_visibility::{TimingGate, VisibilityPath, VisibleCells};

use super::{LightmapLevelView, LightmapPreloadSummary, LightmapStreamingSession};
use crate::render::LevelSetId;
use crate::render_preparation::VisibleRenderPreparation;
use crate::session::level_streaming::SessionStreaming;
use crate::session::level_streaming::test_fixture::RunningLoad;
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::cell_demand::LEAD_UNITS_PER_METRE;
use crate::streaming::cluster_hints::decode_level_hints;
use crate::streaming::issuer_busy::IssuerBusyLog;
use baked_set::{cell_block_ranges, mandatory_blocks, mandatory_cells, mandatory_set_sizes};
use busy_stats::BusyStats;
use frame_driver::{FrameDriver, FrameInput};
use levers::{DEFAULT_LEVERS, EnvLevers, Levers, POOL_LAYERS_ENV, parse_pool_layers};
use mirror::{MirrorStats, WalkMirror};
use modes::{ReadsMode, WalkModes, render_camera};
use pool_mirror::{PoolMirror, pool_sizing};
use postretro_camera_route::{
    ExactRoute, FRAME_SECONDS, MAX_DWELL_FRAMES, RUN_SPEED, WALK_SEED, Walk, WalkKind,
    bake_identity, bake_token, pose_fingerprint,
};
use report::{RunReport, print_run, print_split};
use results::{RunKeys, ShStatus, print_instruments};
use sh_walk::ShRunStats;
use trip_record::{FrameRecord, RunRecord};

const PRL_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_PRL";
const STEPS_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_STEPS";
const RUNS_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_RUNS";
const DEFAULT_STEPS: usize = postretro_camera_route::DEFAULT_STEPS;

fn section_reads(counters: &PrlReadCounters) -> (u64, u64) {
    (
        counters.section_bytes(SectionId::Lightmap as u32),
        counters.section_bytes(SectionId::ShadowmaskAtlas as u32),
    )
}

fn run_label(walk: &Walk, levers: Levers, modes: &WalkModes) -> String {
    format!(
        "{} | L {} m | {}{}{}{}{} | {}",
        walk.kind.label(),
        levers.lead_metres,
        levers.pools_label(),
        levers.drain_cap_label(),
        levers.in_hand_cap_label(),
        levers.slice_count_label(),
        levers.drain_budget_label(),
        modes.label()
    )
}

/// One run's streaming state before its first frame: the level's lightmap
/// session at its levers inside the level's streaming load, driven over a fresh pool
/// mirror. The walks and the world-pose replay (`world_poses`) share it.
struct Rig<'w> {
    view: LightmapLevelView<'w>,
    /// Each cell's blocks: what a drawn cell draws.
    cell_blocks: Vec<Range<u32>>,
    /// The lead L in fixed point.
    lead: u32,
    driver: FrameDriver,
    /// The issuer's busy time on this run's reads.
    issuer_busy: Arc<IssuerBusyLog>,
}

impl<'w> Rig<'w> {
    fn new(world: &'w LevelWorld, levers: Levers, reads: ReadsMode) -> Self {
        let view = LightmapLevelView::of(world).expect("the PRL streams its lightmap");
        let cell_blocks = cell_block_ranges(
            view.manifest
                .lightmap_index()
                .records
                .iter()
                .map(|record| record.cell_id),
            world.cells.len(),
        );

        let hints = decode_level_hints(world.cluster_directory()).expect("id-49 hints");
        let mut session =
            LightmapStreamingSession::new(view, hints.as_deref()).expect("lightmap session");
        // L is the level's: set on the stage, which every frame hands the
        // lightmap demand.
        let mut stage = CellDemand::new(view.residency_set.max_lead);
        stage.set_lead_metres(levers.lead_metres);
        let lead = stage.lead();
        session.controller.set_lead(lead);
        if let Some(cap) = levers.in_hand_cap {
            cap.apply(&mut session.controller);
        }
        if let Some(slices) = levers.slice_count {
            slices.apply(&mut session.controller);
        }
        let mirror = PoolMirror::new(
            view.manifest,
            pool_sizing(world, levers.pool_layers),
            reads.retire_clock(),
        )
        .land_after(pool_mirror::BATCH_LANDING_DRAINS);
        let mirror = plan_at(mirror, levers);
        let issuer_busy = Arc::new(IssuerBusyLog::default());
        let mut streaming = SessionStreaming::default();
        streaming.install_issuer_busy_log(Arc::clone(&issuer_busy));
        if let Some(cap) = levers.drain_cap {
            cap.apply(&mut streaming);
        }
        let mut level = RunningLoad::over(streaming, LevelSetId::for_test(1));
        level.install_cell_demand(stage);
        level.install_lightmap(session);
        let driver = FrameDriver::new(level, mirror, reads, cell_blocks.clone());
        Self {
            view,
            cell_blocks,
            lead,
            driver,
            issuer_busy,
        }
    }

    /// A synchronous preload approximating a settled entry: the spawn cell's
    /// mandatory set, read and installed in one drain before the first frame.
    fn preload(&mut self, spawn_cell: u32) -> LightmapPreloadSummary {
        let (session, mirror) = self.driver.session_and_mirror();
        session.update_camera_set(self.view.residency_set, spawn_cell);
        let summary = session
            .preload(&[], |batch| Ok(mirror.drain(batch)))
            .expect("settled-entry preload");
        assert_eq!(summary.deferred, 0, "a fresh pool never defers a preload");
        assert!(session.settled(), "spawn set resident after preload");
        mirror.begin_play();
        summary
    }
}

/// `mirror` planning its drains at `levers`: on their drain budget's priced
/// clock, else lifted, in their step order, else production's.
fn plan_at(mirror: PoolMirror, levers: Levers) -> PoolMirror {
    mirror
        .budget(levers.drain_limits())
        .price_target_units(levers.target_unit_ns())
        .step_order(levers.step_order.unwrap_or_default())
}

/// One run of `walk` at `levers`. `planar` is this run's own freshly
/// installed mirror in planar mode, so selection's hysteresis starts clean.
fn run(
    world: &LevelWorld,
    walk: &Walk,
    levers: Levers,
    modes: &WalkModes,
    bake: &str,
    mut planar: Option<WalkMirror>,
) -> (RunReport, ShStatus) {
    let mut rig = Rig::new(world, levers, modes.reads);
    let read_counters = rig.view.manifest.read_counters().clone();
    let sh_status = match modes.sh.then(|| sh_walk::sh_session(world)) {
        None => ShStatus::Off,
        Some(None) => ShStatus::NoId50,
        Some(Some(session)) => {
            rig.driver.stream_sh(session);
            ShStatus::On
        }
    };

    let mut report = RunReport {
        layer_bytes: rig.driver.mirror().layer_bytes(),
        mandatory_set: mandatory_set_sizes(
            world,
            rig.view.residency_set,
            &rig.cell_blocks,
            rig.lead,
        ),
        record: RunRecord {
            label: run_label(walk, levers, modes),
            bake: bake.to_string(),
            ..RunRecord::default()
        },
        mirror: planar.is_some().then(MirrorStats::default),
        ..RunReport::default()
    };
    // The walk's frames, drawn before the clock starts: the spawn eye first,
    // then one eye per dwell frame, in the order the run consumes them.
    // Drawing eyes outside the timed region keeps `eye_point` cost out of the
    // measured frame time. The pre-move harness drew eyes inside each frame,
    // so timing against that baseline is not exactly like-for-like.
    let route = ExactRoute::of_walk(world, walk, modes.pitch).expect("the walk has camera cells");
    let mut poses = route.poses.iter();
    let started = Instant::now();

    let spawn_eye = route.spawn;
    let spawn_cell = world.locate_cell(spawn_eye) as u32;
    let before = section_reads(&read_counters);
    let summary = rig.preload(spawn_cell);
    let Rig {
        view,
        cell_blocks,
        lead,
        mut driver,
        issuer_busy,
    } = rig;
    report.preload_pairs = summary.reads.pairs;
    report.preload_millis = summary.elapsed.as_secs_f64() * 1000.0;
    let after = section_reads(&read_counters);
    report.preload_bytes = (after.0 - before.0) + (after.1 - before.1);

    let mut scratch = postretro_visibility::PortalWalkScratch::new();
    let mut mandatory_now = Vec::new();
    let mut mandatory_prev = Vec::new();
    let mut mandatory_cells_now = Vec::new();
    let mut previous_cell = spawn_cell;
    mandatory_blocks(
        view.residency_set,
        &cell_blocks,
        spawn_cell,
        lead,
        &mut mandatory_prev,
    );
    mandatory_cells(
        view.residency_set,
        spawn_cell,
        lead,
        &mut mandatory_cells_now,
    );
    let mut seconds = 0.0f64;
    let frame_budget = Duration::from_secs_f64(FRAME_SECONDS);
    let projection = (modes.projection.hfov_degrees, modes.projection.aspect);

    for (step, &cell) in walk.cells.iter().enumerate() {
        let step_reads_before = section_reads(&read_counters);
        for _ in 0..walk.dwell[step] {
            let frame_started = Instant::now();
            let pose = poses.next().expect("one pose per dwell frame");
            debug_assert_eq!(pose.walk, Some((step as u32, cell)));
            let (eye, yaw) = (pose.eye, pose.yaw);
            let camera = render_camera(eye, yaw, modes.pitch, modes.projection);
            let main = VisibleRenderPreparation::for_level(
                world,
                eye,
                camera.view_projection,
                &[],
                false,
                &mut scratch,
                TimingGate::OFF,
            );
            // The mirror step runs after the camera walk; the main view's sets
            // stay as without it.
            if let (Some(planar), Some(stats)) = (&mut planar, &mut report.mirror) {
                planar.prepare(world, &camera, &main, &cell_blocks, stats);
            }
            let drawn = planar
                .as_ref()
                .map_or(&main.visible_cells, |p| p.drawn_cells(&main.visible_cells));
            let sh_visible = planar.as_ref().map_or(&main.visible_cells, |p| {
                p.sh_visible_cells(&main.visible_cells)
            });
            let camera_cell = main.stats.camera_cell;
            report.locate_mismatch_frames += u64::from(camera_cell != cell);
            match main.stats.path {
                VisibilityPath::PrlPortal { .. } => report.path_portal += 1,
                VisibilityPath::PortalStepLimitFallback { .. } => report.path_step_limit += 1,
                _ => report.path_other += 1,
            }
            let cell_changed = camera_cell != previous_cell;
            if cell_changed {
                // Blocks joining M(c, L), and how many the pool already holds
                // before this frame's drain.
                mandatory_blocks(
                    view.residency_set,
                    &cell_blocks,
                    camera_cell,
                    lead,
                    &mut mandatory_now,
                );
                for &block in &mandatory_now {
                    if mandatory_prev.binary_search(&block).is_err() {
                        report.entering_blocks += 1;
                        report.entering_resident +=
                            u64::from(driver.mirror().model().is_resident(block));
                    }
                }
                std::mem::swap(&mut mandatory_now, &mut mandatory_prev);
                mandatory_cells(
                    view.residency_set,
                    camera_cell,
                    lead,
                    &mut mandatory_cells_now,
                );
                previous_cell = camera_cell;
            }

            let outcome = driver.frame(
                FrameInput {
                    visible_cells: drawn,
                    sh_visible_cells: sh_visible,
                    camera_cell,
                    path: main.stats.path,
                    seconds,
                },
                view.residency_set,
            );
            // Drawn blocks outside M(c, L) that are still not resident after
            // this frame's drain: the frame samples them SH-only.
            let mut outside_missing = 0u32;
            if let (VisibilityPath::PrlPortal { .. }, VisibleCells::Culled(cells)) =
                (main.stats.path, drawn)
            {
                for &drawn_cell in cells {
                    for block in cell_blocks[drawn_cell as usize].clone() {
                        // After the swap above, `mandatory_prev` holds the
                        // current camera cell's set.
                        if mandatory_prev.binary_search(&block).is_err()
                            && !driver.mirror().model().is_resident(block)
                        {
                            outside_missing += 1;
                        }
                    }
                }
            }
            if let VisibleCells::Culled(cells) = drawn {
                for &drawn_cell in cells {
                    let blocks = cell_blocks[drawn_cell as usize].len() as u32;
                    if blocks > 0 && mandatory_cells_now.binary_search(&drawn_cell).is_err() {
                        report.outside_cells.add(blocks);
                    }
                }
            }
            report.tallies.add(step == 0, &outcome);
            let (outside, not_resident) = (outcome.outside, outcome.not_resident);
            if step == 0 {
                report.spawn.add(outside, not_resident, outside_missing);
                report
                    .causes_spawn
                    .add(outcome.deferred, outcome.left_behind);
            } else {
                report
                    .causes_play
                    .add(outcome.deferred, outcome.left_behind);
                if walk.teleport[step] {
                    report.teleport.add(outside, not_resident, outside_missing);
                } else {
                    report.adjacent.add(outside, not_resident, outside_missing);
                    if cell_changed {
                        report
                            .adjacent_change_frames
                            .add(outside, not_resident, outside_missing);
                    }
                }
            }
            report.record.frames.push(FrameRecord::of(
                pose_fingerprint(step, cell, eye, yaw, modes.pitch, projection),
                step == 0,
                main.stats.path,
                &outcome,
            ));
            if outside > 0 && report.first_outside.len() < 8 {
                report.first_outside.push((step, camera_cell, outside));
            }
            if not_resident > 0 && report.first_not_resident.len() < 8 {
                report
                    .first_not_resident
                    .push((step, camera_cell, not_resident));
            }
            if cell_changed {
                report.residency_nanos_change.push(outcome.residency_nanos);
            } else {
                report.residency_nanos_steady.push(outcome.residency_nanos);
                if outcome.delivered > 0 {
                    report.prepare_with_completions.push(outcome.prepare_nanos);
                    report.max_admitted_bytes = report.max_admitted_bytes.max(outcome.delivered);
                } else {
                    report
                        .prepare_without_completions
                        .push(outcome.prepare_nanos);
                }
                for (parts, value) in report.steady_parts.iter_mut().zip([
                    outcome.prepare_nanos,
                    outcome.apply_nanos,
                    outcome.finish_nanos,
                ]) {
                    parts.push(value);
                }
            }
            report.frames += 1;
            seconds += FRAME_SECONDS;
            if let VisibleCells::Culled(cells) = main.visible_cells {
                scratch.recycle_cells(cells);
            }
            if modes.reads == ReadsMode::RealTime && driver.streaming() {
                report.paced_frames += 1;
                if let Some(rest) = frame_budget.checked_sub(frame_started.elapsed()) {
                    std::thread::sleep(rest);
                }
            }
        }
        if step == 0
            && let Some(counters) = driver.sh_counters()
        {
            report.sh = Some(ShRunStats {
                spawn_misses: counters.misses,
                spawn_buckets: counters.miss_buckets,
                counters,
                workers: None,
            });
        }
        let bytes = driver.session().controller.residency_bytes();
        report.step_bytes.push([
            bytes.resident_lightmap_bytes,
            bytes.resident_shadowmask_bytes,
            bytes.mandatory_lightmap_bytes,
            bytes.mandatory_shadowmask_bytes,
        ]);
        let after = section_reads(&read_counters);
        report
            .step_reads
            .push((after.0 - step_reads_before.0, after.1 - step_reads_before.1));
    }

    report.record.locate_mismatches = report.locate_mismatch_frames;
    if let (Some(sh), Some(counters)) = (&mut report.sh, driver.sh_counters()) {
        sh.counters = counters;
        sh.workers = driver.sh_worker_stats();
    }
    report.lightmap_decode = driver.session().ledger().decode_stats();
    let (counters, physical_reads, mirror) = driver.finish();
    report.counters = Some(counters);
    report.physical_reads = physical_reads;
    report.wall = started.elapsed();
    report.pool = mirror.stats.clone();
    // The issuer has retired: every read it made is logged.
    report.issuer_busy = BusyStats::of(&issuer_busy.samples());
    (report, sh_status)
}

#[test]
#[ignore = "measurement helper; set POSTRETRO_LIGHTMAP_WALK_PRL"]
fn lightmap_residency_walks_from_prl() {
    let path = std::env::var(PRL_ENV).unwrap_or_else(|_| panic!("{PRL_ENV} must name a PRL"));
    let steps = std::env::var(STEPS_ENV)
        .ok()
        .map(|s| s.parse::<usize>().expect("steps"))
        .unwrap_or(DEFAULT_STEPS);
    let runs = std::env::var(RUNS_ENV).unwrap_or_else(|_| "all".to_string());
    let modes = WalkModes::from_env();
    // Held for the whole test: every pool the walks spawn is sized on this
    // thread.
    let _cores = modes.cores.apply();
    let recorded = modes.record_in.as_deref().map(|record| {
        let runs = trip_record::read_records(record).unwrap_or_else(|why| panic!("{why}"));
        (record, runs)
    });

    let load_started = Instant::now();
    let world = postretro_level_loader::load_prl(&path).expect("load PRL");
    let bake = bake_identity(&path, &world);
    println!(
        "PRL: {path}\nloaded in {:.1} s\nbake read: {bake}",
        load_started.elapsed().as_secs_f64()
    );
    let view = LightmapLevelView::of(&world)
        .expect("the PRL must stream its lightmap: id 51, portals, POSTRETRO_LIGHTMAP_STREAMING");
    println!(
        "{} blocks, {} cells, max lead {:.1} m; steps {steps}, {RUN_SPEED} m/s at 60 Hz, \
         dwell capped at {MAX_DWELL_FRAMES} frames, 4 headings 90 deg apart, {}, seed \
         {WALK_SEED:#x}",
        view.manifest.block_count(),
        world.cells.len(),
        view.residency_set.max_lead as f32 / LEAD_UNITS_PER_METRE as f32,
        modes.label(),
    );
    // One install serves the header's count and the first run; each later
    // run installs its own.
    let mut first_mirror = modes.planar.then(|| WalkMirror::install(&world));
    match &first_mirror {
        Some(mirror) => println!(
            "planar on: the play frame's mirror step at the very high preset, {} candidate \
             planes; drawn cells = main visible ∪ the mirror's drawable visible cells",
            mirror.candidate_planes(),
        ),
        None => println!("planar off: camera walk only"),
    }

    println!("cores: {}", modes.cores.pools_line());
    match (modes.sh, world.sh_stream_manifest().is_some()) {
        (false, _) => println!("SH off: lightmap only"),
        (true, true) => println!(
            "SH on: cluster SH streams through its production controller, issuer route and \
             decode pool beside the lightmap; the renderer's SH drain accepts every ready \
             cluster and composes once per frame"
        ),
        (true, false) => println!(
            "SH on requested, but the level has no streamed id 50 (or loaded with \
             POSTRETRO_SH_STREAMING=off): every run streams the lightmap alone"
        ),
    }

    let bound = pool_sizing(&world, DEFAULT_LEVERS.pool_layers).bound;
    println!(
        "id 58 bound {} lightmap and {} mask layers",
        bound.lightmap, bound.mask
    );
    let default = DEFAULT_LEVERS;
    let mut configs = vec![default];
    if runs == "all" {
        configs.push(Levers {
            pool_layers: bound.map(Some),
            ..default
        });
        for lead_metres in [0.0, 32.0] {
            configs.push(Levers {
                lead_metres,
                ..default
            });
        }
    }
    if let Ok(runs) = std::env::var(POOL_LAYERS_ENV) {
        configs = parse_pool_layers(&runs, bound)
            .unwrap_or_else(|why| panic!("{why}"))
            .into_iter()
            .map(|pool_layers| Levers {
                pool_layers,
                ..default
            })
            .collect();
    }
    let env_levers = EnvLevers::read(modes.reads);
    for config in &mut configs {
        env_levers.apply_to(config);
    }
    let mut records = Vec::new();
    for kind in WalkKind::ALL {
        let walk = Walk::build(&world, kind, steps);
        println!(
            "\n### {}: {} steps, {} teleports, {} frames ({:.0} s of play)",
            kind.label(),
            walk.cells.len(),
            walk.teleports(),
            walk.frames(),
            walk.frames() as f64 * FRAME_SECONDS,
        );
        for &levers in &configs {
            let planar = first_mirror
                .take()
                .or_else(|| modes.planar.then(|| WalkMirror::install(&world)));
            let (report, sh) = run(&world, &walk, levers, &modes, &bake, planar);
            print_run(&walk, levers, &report);
            print_instruments(
                &RunKeys {
                    prl: &path,
                    bake: &bake,
                    walk: &walk,
                    levers,
                    modes: &modes,
                    sh,
                },
                &report,
            );
            // After the result line is printed and appended: a failing run
            // keeps its evidence.
            report.tallies.assert_sums(
                report
                    .counters
                    .as_ref()
                    .expect("the run recorded its counters"),
            );
            let own = &report.record;
            print_split("its own trip record", &trip_record::split(own, own), false);
            if let Some((file, runs)) = &recorded {
                let pair = runs
                    .iter()
                    .find(|run| run.label == own.label)
                    .ok_or_else(|| format!("{file} holds no run labelled {:?}", own.label))
                    .and_then(|run| {
                        println!("   recorded run read: {}", run.bake);
                        // Only a real id-51 hash both runs share proves the
                        // same bake; two `id51=none` runs prove nothing.
                        let id51 = bake_token(&run.bake, "id51").filter(|id| *id != "none");
                        if id51.is_some()
                            && id51 == bake_token(&own.bake, "id51")
                            && bake_token(&run.bake, "walk_epoch")
                                != bake_token(&own.bake, "walk_epoch")
                        {
                            return Err(
                                "this build's walk epoch differs from the recorded run's but \
                                 both read the same id 51: a rect run on a pre-bump bake is \
                                 invalid (O14)"
                                    .to_string(),
                            );
                        }
                        trip_record::split(run, own)
                    });
                print_split(&format!("{file}'s trip record"), &pair, true);
            }
            records.push(report.record);
        }
    }
    if let Some(file) = &modes.record_out {
        trip_record::write_records(file, &records).expect("write the trip record");
        println!("\ntrip record written: {file} ({} runs)", records.len());
    }
}
