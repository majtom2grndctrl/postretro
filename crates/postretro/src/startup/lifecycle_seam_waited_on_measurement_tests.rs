//! Measurement helper: the running level's data, landing or not behind a resize
//! of the held one's. The drain counters it reads are a dev-tools build's.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard) · content/dev/maps/stress-seam.README.md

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
        stand_at(app, hall());
    });
    watched.rig.stand = Some(hall());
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
