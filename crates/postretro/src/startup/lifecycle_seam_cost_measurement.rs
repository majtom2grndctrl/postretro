//! Measurement helper: what a seam crossing between two large levels costs. How
//! long each pool resize takes and holds the lightmap, what the seam policy and
//! the fit guard's weighing take each frame, what a held level at window size
//! adds to a frame, and how much later the running level's data lands when it
//! waits on a resize of the other's.
//!
//! The stress pair and a dense dev map, freshly baked, on the frames
//! `lifecycle_beside_frame_cost_measurement.rs` describes. Run one at a time,
//! in release, on a quiet machine:
//!
//! ```text
//! POSTRETRO_REQUIRE_GPU=1 cargo test --release -p postretro-engine --bin postretro-engine \
//!   what_a_seam_crossing_costs_a_frame -- --ignored --nocapture --test-threads=1
//! POSTRETRO_REQUIRE_GPU=1 POSTRETRO_FRAME_COST_MAPS=campaign-test \
//!   cargo test --release -p postretro-engine --bin postretro-engine \
//!   how_long_a_resize_holds_a_dense_lightmap -- --ignored --nocapture --test-threads=1
//! POSTRETRO_REQUIRE_GPU=1 POSTRETRO_SEAM_WAITED_ON=none|lightmap|sh \
//!   cargo test --release -p postretro-engine --bin postretro-engine --features dev-tools \
//!   how_much_later_data_lands_behind_a_waited_on_resize -- --ignored --nocapture --test-threads=1
//! ```
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard) · content/dev/maps/stress-seam.README.md

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::Vec3;
use postretro_level_format::lightmap_pool::{PerPool, PoolKind};
use postretro_level_format::pool_window_cost::WindowedLightmapPools;
use postretro_memory::HighWaterRead;

use super::*;
use crate::render::{LightmapPoolResize, MemoryReads, ShPoolStepKind, ShPoolStepStage};
use crate::session::lightmap_residency::walk_measurement::seam_region::window_bounds;

const SEAM: &str = "stress_seam";
const STEADY: usize = 600;
/// A stand-in window's reach, and how many places it is tried at.
const REACH_METRES: f32 = 8.0;
const PLACES: usize = 200;

/// The poses the pair's generator prints. B is A turned half round the seam.
fn standing_at(position: [f32; 3], yaw_degrees: f32) -> PresentedPose {
    PresentedPose {
        position: Vec3::from_array(position),
        yaw: yaw_degrees.to_radians(),
        pitch: 0.0,
    }
}

fn turned(pose: PresentedPose) -> PresentedPose {
    let Vec3 { x, y, z } = pose.position;
    PresentedPose {
        position: Vec3::new(-x, y, -z),
        yaw: pose.yaw + std::f32::consts::PI,
        ..pose
    }
}

fn seam_mouth() -> PresentedPose {
    standing_at([-6.5, 0.81, 20.32], 0.0)
}

fn hall() -> PresentedPose {
    standing_at([0.0, 0.81, 153.01], 0.0)
}

/// A run of frames that left a level's lightmap pools held.
#[derive(Debug, Clone, Copy)]
struct Hold {
    set: LevelSetId,
    from: Instant,
    drains: u64,
    layers: PerPool<u32>,
}

/// What the rig's frames showed of pools changing size.
struct Watched {
    rig: Rig,
    hold: Option<Hold>,
    /// The last frame's figures: whose, and its drains held so far.
    held_drains: Option<(LevelSetId, u64)>,
    sh: Option<(ShPoolStepKind, Instant, usize, u32)>,
    /// Frames in a row a size change of the running level's has waited.
    waiting: usize,
    /// The longest hold, in drains and milliseconds.
    longest: (u64, f64),
}

impl Watched {
    fn new(rig: Rig) -> Self {
        Self {
            rig,
            hold: None,
            held_drains: None,
            sh: None,
            waiting: 0,
            longest: (0, 0.0),
        }
    }

    fn renderer(&self) -> &Renderer {
        self.rig.app.renderer.as_ref().unwrap()
    }

    fn running(&self) -> LevelSetId {
        active_set(&self.rig.app).expect("a running level")
    }

    fn layers(&self, set: LevelSetId) -> PerPool<u32> {
        let counters = self.renderer().lightmap_stream_counters(set);
        counters.expect("its lightmap streams").pool_layers
    }

    fn slots(&self, set: LevelSetId) -> u32 {
        let sh = self.renderer().sh_residency_snapshot(set);
        sh.map_or(0, |sh| sh.dense_slot_capacity)
    }

    /// `set`'s pools begun changing size and not over: the lightmap's, the SH's.
    fn changes(&self, set: LevelSetId) -> [bool; 2] {
        let renderer = self.renderer();
        let step = renderer.sh_pool_step(set).ok().flatten();
        [
            renderer.lightmap_pools_change(set) == Ok(true),
            step.is_some_and(|step| step.stage != ShPoolStepStage::Waiting),
        ]
    }

    /// One frame, filed under the resize it saw, if any, else under `phase`.
    fn frame(&mut self, phase: Phase, verb: impl FnOnce(&mut App)) {
        self.rig.frame(phase, verb);
        let running = self.running();
        let changes = self.changes(running);
        let phase = match changes {
            [true, _] => Phase::LightmapResize,
            [_, true] => Phase::ShResize,
            _ => phase,
        };
        self.weigh_once_more(phase, changes);
        self.rig.frames.last_mut().unwrap().phase = phase;
        self.watch_wait(running, changes);
        self.watch_hold(running);
        self.watch_sh(running);
        let renderer = self.rig.app.renderer.as_mut().unwrap();
        if let Some(over) = renderer.take_weighed_change() {
            let mib = |bytes: u64| bytes as f64 / f64::from(1 << 20);
            println!(
                "  the guard's {:?} of {:?} is over: {:.1} MiB projected, {:.1} at its peak",
                over.cause,
                over.change,
                mib(over.projected_bytes),
                mib(over.peak_bytes)
            );
        }
    }

    /// Time the weighing apart from the policy, where a second one in a frame
    /// changes nothing: a level alone, a change under way, or two at rest.
    fn weigh_once_more(&mut self, phase: Phase, changes: [bool; 2]) {
        let alone = !self.renderer().guards_residency();
        if !(alone || changes.contains(&true) || phase == Phase::Held) {
            return;
        }
        let from = Instant::now();
        self.rig.app.weigh_pool_changes();
        self.rig.frames.last_mut().unwrap().weigh = Some(ms(from.elapsed()));
    }

    /// Tell once of a size change that has waited to begin for a second.
    fn watch_wait(&mut self, set: LevelSetId, changes: [bool; 2]) {
        let waits = !changes.contains(&true) && !self.steps(set).is_empty();
        self.waiting = if waits { self.waiting + 1 } else { 0 };
        if self.waiting == 60 {
            println!("  has waited 60 frames to begin: {}", self.steps(set));
            self.print_held("While it waits");
        }
    }

    /// The size changes `set`'s pools stand in or wait to begin.
    fn steps(&self, set: LevelSetId) -> String {
        let renderer = self.renderer();
        let lightmap = PoolKind::ALL.into_iter().filter_map(|kind| {
            let step = renderer.lightmap_pool_step(set, kind).ok().flatten()?;
            Some(format!("{kind:?} {step:?}"))
        });
        let sh = renderer.sh_pool_step(set).ok().flatten();
        let sh = sh.map(|step| format!("SH {step:?}"));
        lightmap.chain(sh).collect::<Vec<_>>().join("; ")
    }

    fn watch_hold(&mut self, set: LevelSetId) {
        let counters = self.renderer().lightmap_stream_counters(set);
        let held = counters.expect("its lightmap streams").held_drains;
        let before = self.held_drains.replace((set, held));
        let grew = before.is_some_and(|(of, drains)| of == set && held > drains);
        let layers = self.layers(set);
        match (&mut self.hold, grew) {
            (Some(hold), true) => hold.drains += 1,
            (None, true) => {
                self.hold = Some(Hold {
                    set,
                    from: self.rig.started,
                    drains: 1,
                    layers,
                });
            }
            (Some(hold), false) => {
                let took = ms(self.rig.started - hold.from);
                println!(
                    "  lightmap held for {} drains, {took:.1} ms: {:?} to {layers:?} layers",
                    hold.drains, hold.layers
                );
                if hold.set == set {
                    self.longest.0 = self.longest.0.max(hold.drains);
                    self.longest.1 = self.longest.1.max(took);
                }
                self.hold = None;
            }
            (None, false) => {}
        }
    }

    fn watch_sh(&mut self, set: LevelSetId) {
        let step = self.renderer().sh_pool_step(set).ok().flatten();
        let step = step.filter(|step| step.stage != ShPoolStepStage::Waiting);
        let slots = self.slots(set);
        match (&mut self.sh, step) {
            (Some((_, _, frames, _)), Some(_)) => *frames += 1,
            (None, Some(step)) => self.sh = Some((step.kind, self.rig.started, 1, slots)),
            (Some((kind, from, frames, before)), None) => {
                let took = ms(self.rig.started - *from);
                println!("  SH {kind:?}: {frames} frames, {took:.1} ms: {before} to {slots} slots");
                self.sh = None;
            }
            (None, None) => {}
        }
    }

    /// Frames filed under `phase` until `done`: how many, and their time.
    fn until(&mut self, what: &str, phase: Phase, done: impl Fn(&Self) -> bool) {
        let (from, mut frames) = (Instant::now(), 0);
        while !done(self) {
            let late = from.elapsed() >= APP_LOAD_TIMEOUT;
            if late {
                self.print_held(what);
            }
            assert!(
                !late,
                "{what}: never happened; {} waits, {:?} layers, {} slots, {:?}",
                self.steps(self.running()),
                self.layers(self.running()),
                self.slots(self.running()),
                self.rig.app.level_loads,
            );
            self.frame(phase, |_| {});
            frames += 1;
        }
        println!("{what}: {frames} frames, {:.1} ms", ms(from.elapsed()));
    }

    fn frames(&mut self, phase: Phase, count: usize) {
        for _ in 0..count {
            self.frame(phase, |_| {});
        }
    }

    fn settled(&self, set: LevelSetId) -> bool {
        self.rig.app.settle_answer(Some(set)).0.settled()
    }

    /// A's pools at its window's size, B held at its own and settled there.
    fn cross_to_held(&mut self, beside: &CommitCase) -> LevelSetId {
        let whole = self.layers(self.running());
        self.frame(Phase::Stages, |app| {
            let through = SetBuild::ThroughSeam(Arc::from(SEAM));
            begin_beside_building(app, beside, through, |_| {});
        });
        self.until("A shrunk and B's pools made", Phase::Stages, |watched| {
            held(&watched.rig.app)
        });
        let window = self.layers(self.running());
        assert!(window.lightmap < whole.lightmap && window.mask < whole.mask);
        let beside = held_set(&self.rig.app);
        self.until("B settled", Phase::Settling, |watched| {
            watched.settled(beside)
        });
        beside
    }

    /// Both of `set`'s lightmap pools asked for `bound`, until they stand there.
    fn resize(
        &mut self,
        set: LevelSetId,
        what: &str,
        resize: fn(u32) -> LightmapPoolResize,
        bound: PerPool<u32>,
        pools: &WindowedLightmapPools,
    ) {
        self.frame(Phase::After, |app| {
            let renderer = app.renderer.as_mut().unwrap();
            for kind in PoolKind::ALL {
                let asked = renderer.ask_lightmap_pool_resize(set, kind, resize(bound[kind]));
                assert_eq!(asked, Ok(true));
            }
        });
        let to = pools.layers_at(bound);
        self.until(what, Phase::After, |watched| {
            watched.layers(set) == to && watched.changes(set) == [false; 2]
        });
        self.frames(Phase::After, STILL_FRAMES);
    }

    /// What the device holds, for each level and for all.
    fn print_held(&self, when: &str) {
        let held = self.renderer().memory_snapshot_with(MemoryReads {
            high_water: HighWaterRead::Peek,
            ..MemoryReads::default()
        });
        let mib = |bytes: u64| bytes as f64 / f64::from(1 << 20);
        println!(
            "  {when}: {:.1} MiB, at most {:.1} so far",
            held.families
                .iter()
                .map(|row| mib(row.bytes()))
                .sum::<f64>(),
            mib(held.peaks.total_bytes)
        );
        let mut lifetimes: BTreeMap<String, Vec<(f64, String)>> = BTreeMap::new();
        for row in &held.families {
            let bytes = mib(row.bytes());
            if bytes >= 0.05 {
                let family = format!("{:?} {bytes:.1}", row.family);
                let rows = lifetimes.entry(format!("{:?}", row.lifetime));
                rows.or_default().push((bytes, family));
            }
        }
        for (lifetime, mut rows) in lifetimes {
            rows.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
            let total: f64 = rows.iter().map(|row| row.0).sum();
            let rows: Vec<_> = rows.into_iter().map(|row| row.1).collect();
            println!("  {when}, {lifetime}: {total:.1} MiB: {}", rows.join(", "));
        }
    }

    fn report_step(&self, test: &str) {
        println!("{test}: microseconds a frame, p50 / p95 / p99 / max");
        for phase in [
            Phase::Alone,
            Phase::Stages,
            Phase::Settling,
            Phase::Held,
            Phase::LightmapResize,
            Phase::ShResize,
            Phase::After,
        ] {
            let frames = self.rig.frames.iter();
            let frames: Vec<_> = frames.filter(|frame| frame.phase == phase).collect();
            let figures = |of: &dyn Fn(&FrameCost) -> Option<f64>| {
                let mut values: Vec<f64> = frames.iter().filter_map(|frame| of(frame)).collect();
                values.sort_unstable_by(f64::total_cmp);
                let last = values.len().checked_sub(1)?;
                let at = |share: f64| 1e3 * values[(last as f64 * share).round() as usize];
                Some(format!(
                    "{:.1} / {:.1} / {:.1} / {:.1} (x{})",
                    at(0.5),
                    at(0.95),
                    at(0.99),
                    at(1.0),
                    values.len()
                ))
            };
            if let Some(seam) = figures(&|frame| Some(frame.seam)) {
                let weigh = figures(&|frame| frame.weigh);
                let weigh = weigh.unwrap_or_else(|| "not timed apart".to_owned());
                println!("  {phase:?}: policy and weighing {seam}; weighing alone {weigh}");
            }
        }
        let (drains, took) = self.longest;
        println!("{test}: the longest lightmap hold, {drains} drains, {took:.1} ms");
    }
}

fn stress_pair(test: &str) -> Option<(Watched, CommitCase)> {
    let (a, b) = (dev_map("stress-seam-a")?, dev_map("stress-seam-b")?);
    let mut rig = Rig::new(test)?;
    rig.enter(&a);
    rig.app.hold_camera_at(seam_mouth());
    rig.beside_at = Some(turned(seam_mouth()));
    rig.run_until_still();
    Some((Watched::new(rig), b))
}

#[test]
#[ignore = "measurement helper; the stress pair baked, release, a quiet machine"]
fn what_a_seam_crossing_costs_a_frame() {
    let test = "what_a_seam_crossing_costs_a_frame";
    let Some((mut watched, b)) = stress_pair(test) else {
        return;
    };
    watched.frames(Phase::Alone, STEADY);
    watched.print_held("A alone");
    let level_b = watched.cross_to_held(&b);
    watched.frames(Phase::Settling, STILL_FRAMES);
    watched.frames(Phase::Held, STEADY);
    watched.print_held("B held");

    let level_a = watched.running();
    watched.frame(Phase::Commit, |app| {
        commit_held(app);
        app.hold_camera_at(turned(seam_mouth()));
    });
    assert_eq!(watched.running(), level_b);
    watched.until("A left", Phase::After, |watched| {
        let gone = !resident_sets(&watched.rig.app).contains(&level_a);
        gone && !watched.renderer().guards_residency()
    });
    let window = watched.layers(level_b);
    watched.rig.app.hold_camera_at(turned(hall()));
    watched.until("B whole again", Phase::After, |watched| {
        let stands = watched.layers(level_b).lightmap > window.lightmap;
        let whole = watched.renderer().lightmap_whole_map_layers(level_b);
        stands
            && whole == Ok(watched.layers(level_b))
            && !watched.rig.app.seam_pools.at_window_size()
            && watched.changes(level_b) == [false; 2]
    });
    watched.until("B settled in its hall", Phase::After, |watched| {
        watched.settled(level_b)
    });
    watched.rig.report(test, "stress-seam-a,stress-seam-b");
    watched.report_step(test);
}

/// A level that carries no seam, asked to shrink to a window's size, then to
/// regrow: the largest window that is smaller than the whole map in a pool, then
/// in each. The more a window keeps, the longer its shrink holds.
#[test]
#[ignore = "measurement helper; a baked dev map, release, a quiet machine"]
fn how_long_a_resize_holds_a_dense_lightmap() {
    let test = "how_long_a_resize_holds_a_dense_lightmap";
    let Some((names, cases)) = maps("stress-warren-hallway-inspection") else {
        return;
    };
    let Some(mut rig) = Rig::new(test) else {
        return;
    };
    rig.enter(&cases[0]);
    let level = rig.app.level.as_ref().unwrap();
    let manifest = level.lightmap_stream_manifest().expect("it streams");
    let blocks = (manifest.lightmap_index(), manifest.shadowmask_index());
    let pools = WindowedLightmapPools::of_indices(blocks.0, blocks.1).expect("it has lightmaps");
    let whole_bound = manifest.pool_bound().expect("it stores its bound").layers();
    let whole = pools.layers_at(whole_bound);
    let windows = window_bounds(level, REACH_METRES, PLACES);
    let tried = windows.len();
    let largest = |smaller: &dyn Fn(PerPool<u32>) -> bool| {
        let fits = windows
            .iter()
            .filter(|(_, _, bound)| smaller(pools.layers_at(*bound)));
        let most = fits.max_by_key(|(cell, _, bound)| {
            let layers = pools.layers_at(*bound);
            (layers.lightmap + layers.mask, std::cmp::Reverse(*cell))
        });
        most.copied()
    };
    let one = largest(&|layers| layers.lightmap < whole.lightmap);
    let both = largest(&|layers| layers.lightmap < whole.lightmap && layers.mask < whole.mask);
    assert!(
        one.is_some(),
        "no window of {tried} is smaller than {whole:?}"
    );

    let mut watched = Watched::new(rig);
    watched.print_held("Entered");
    for (pools_shrunk, window) in [("a pool", one), ("each pool", both)] {
        let Some((cell, middle, bound)) = window else {
            println!("{test} {names}: no window of {tried} shrinks {pools_shrunk}");
            continue;
        };
        println!(
            "{test} {names}: from cell {cell}, the largest of {tried} windows of {REACH_METRES} m \
             that shrinks {pools_shrunk}, {:?} layers of {whole:?}",
            pools.layers_at(bound)
        );
        watched.rig.app.hold_camera_at(PresentedPose {
            position: middle,
            yaw: 0.0,
            pitch: 0.0,
        });
        watched.rig.run_until_still();
        watched.frames(Phase::Alone, STILL_FRAMES);
        let set = watched.running();
        assert_eq!(watched.layers(set), whole);
        watched.resize(set, "shrunk", LightmapPoolResize::Shrink, bound, &pools);
        watched.resize(
            set,
            "regrown",
            LightmapPoolResize::Regrow,
            whole_bound,
            &pools,
        );
    }
    watched.report_step(test);
}

/// The running level's data, landing or not behind a resize of the held one's.
/// The drain counters it reads are a dev-tools build's.
#[cfg(feature = "dev-tools")]
mod waited_on {
    use postretro_level_format::memory_target::GPU_MEMORY_TARGET_BYTES;

    use super::*;
    use crate::render::{LightmapPoolStepCause, ShPoolResize};
    use crate::seam_pools::Crossing;

    /// Frames nothing may land in for a run to count as over.
    const LANDED_FRAMES: usize = 120;

    /// What of the running level's has landed, and its stream's builds.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    struct Landed {
        blocks: u64,
        clusters: u64,
        sh_bytes: u64,
        sh_built: (u64, u64),
        batches: (u64, u64),
    }

    impl Watched {
        fn landed(&self) -> Landed {
            let lightmap = self.renderer().lightmap_stream_counters(self.running());
            let lightmap = lightmap.expect("its lightmap streams");
            let sh = self.renderer().playback_drain_counters().sh_drain;
            let sh = sh.expect("its SH streams");
            Landed {
                blocks: lightmap.installs,
                clusters: sh.installed_clusters,
                sh_bytes: sh.installed_bytes,
                sh_built: (sh.stream_batch_bytes, sh.stream_build_ns),
                batches: (lightmap.stream_batches, lightmap.stream_build_ns),
            }
        }

        /// The running level's growths that wait to start: a lightmap or mask
        /// pool's, its SH pools'.
        fn needs(&self) -> [bool; 2] {
            let (renderer, set) = (self.renderer(), self.running());
            let lightmap = PoolKind::ALL.into_iter().any(|kind| {
                let step = renderer.lightmap_pool_step(set, kind).ok().flatten();
                step.is_some_and(|step| step.cause == LightmapPoolStepCause::NeedGrowth)
            });
            let sh = renderer.sh_pool_step(set).ok().flatten();
            [
                lightmap,
                sh.is_some_and(|step| step.kind == ShPoolStepKind::Need),
            ]
        }
    }

    /// The running level's eye moves while its pools may not grow, so it asks
    /// for what its window-sized pools can take and waits for more. The run
    /// `POSTRETRO_SEAM_WAITED_ON` names decides whether a resize of the held
    /// level's is under way for its growth to wait on; the demand is the same
    /// in each.
    #[test]
    #[ignore = "measurement helper; the stress pair baked, release, a quiet machine"]
    fn how_much_later_data_lands_behind_a_waited_on_resize() {
        let test = "how_much_later_data_lands_behind_a_waited_on_resize";
        let waited_on = std::env::var("POSTRETRO_SEAM_WAITED_ON").unwrap_or("none".to_owned());
        let Some((mut watched, b)) = stress_pair(test) else {
            return;
        };
        let level_b = watched.cross_to_held(&b);
        watched.frames(Phase::Held, STILL_FRAMES);

        watched.frame(Phase::Held, |app| {
            let renderer = app.renderer.as_mut().unwrap();
            // The held level whole may not fit beside the running one.
            renderer.set_fit_guard_target(u64::MAX);
            match waited_on.as_str() {
                "none" => {}
                "lightmap" => {
                    let whole = renderer.lightmap_whole_map_bound(level_b).unwrap();
                    for kind in PoolKind::ALL {
                        let regrow = LightmapPoolResize::Regrow(whole[kind]);
                        let asked = renderer.ask_lightmap_pool_resize(level_b, kind, regrow);
                        assert_eq!(asked, Ok(true));
                    }
                }
                "sh" => {
                    let whole = renderer.sh_whole_map_bound(level_b).unwrap();
                    let regrow = ShPoolResize::Regrow(whole);
                    renderer.ask_sh_pool_resize(level_b, regrow).unwrap();
                }
                other => panic!("POSTRETRO_SEAM_WAITED_ON: {other:?} is not none, lightmap or sh"),
            }
        });
        if waited_on != "none" {
            watched.until("B's resize begun", Phase::Held, |watched| {
                watched.changes(level_b).contains(&true)
            });
        }

        let before = watched.landed();
        let mut seen: Vec<(f64, Landed)> = Vec::new();
        let (mut still, mut waiting, mut behind) = (0, [0; 2], 0);
        let from = Instant::now();
        watched.frame(Phase::Held, |app| {
            app.seam_pools.set_crossing(Crossing {
                wait_open: false,
                swap_queued: true,
            });
            app.renderer.as_mut().unwrap().set_fit_guard_target(0);
            app.hold_camera_at(hall());
        });
        while still < LANDED_FRAMES {
            assert!(from.elapsed() < APP_LOAD_TIMEOUT, "it never went still");
            let now = watched.landed();
            let last = seen.last().map(|&(_, landed)| landed);
            still = if last == Some(now) { still + 1 } else { 0 };
            seen.push((ms(from.elapsed()), now));
            let needs = watched.needs();
            for (frames, needs) in waiting.iter_mut().zip(needs) {
                *frames += usize::from(needs);
            }
            let changing = watched.changes(level_b).contains(&true);
            behind += usize::from(needs.contains(&true) && changing);
            watched.frame(Phase::Held, |_| {});
        }
        let end = seen.last().unwrap().1;
        println!(
            "{test}: waited on {waited_on}: of {} frames a lightmap growth waited {}, an \
             SH one {}, {behind} behind B's; {} blocks landed, {} clusters of {:.2} MiB",
            seen.len(),
            waiting[0],
            waiting[1],
            end.blocks - before.blocks,
            end.clusters - before.clusters,
            (end.sh_bytes - before.sh_bytes) as f64 / f64::from(1 << 20),
        );
        let share = |share: f64, of: fn(Landed) -> u64| {
            let (first, last) = (of(before), of(end));
            if first == last {
                return "none".to_owned();
            }
            let mark = first + ((last - first) as f64 * share).ceil() as u64;
            let at = seen.iter().position(|&(_, landed)| of(landed) >= mark);
            let at = at.expect("the last read holds them all");
            format!("{at} frames, {:.1} ms", seen[at].0)
        };
        for at in [0.01, 0.25, 0.5, 0.75, 1.0] {
            println!(
                "  {:.0}%: lightmap blocks after {}; SH bytes after {}",
                at * 100.0,
                share(at, |landed| landed.blocks),
                share(at, |landed| landed.sh_bytes),
            );
        }
        let batch = end.batches.1 as f64 / 1e6 / end.batches.0.max(1) as f64;
        let (bytes, ns) = end.sh_built;
        let rate = bytes as f64 / f64::from(1 << 20) / (ns as f64 / 1e6);
        println!(
            "  A's stream: {} lightmap batches of {batch:.2} ms, SH at {rate:.2} MiB a ms; so \
             four batches are {:.1} ms and 32 MiB of SH {:.1} ms",
            end.batches.0,
            4.0 * batch,
            32.0 / rate,
        );
        let renderer = watched.rig.app.renderer.as_mut().unwrap();
        renderer.set_fit_guard_target(GPU_MEMORY_TARGET_BYTES);
    }
}
