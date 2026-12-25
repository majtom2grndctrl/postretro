//! A walk's pool size changes in its prose report and its result line.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

// Result keys, each a whole-run figure, the spawn step included, unless said
// otherwise:
// - `growth`, `region`, `creation_frames`: the levers, null when unset;
//   `window_layers` and `window_bound`: the region's, lightmap then mask.
// - `region_entries`, `region_frames`: crossings in, and frames inside.
// - `lm_swap_wait_late`: drawn block-frames, after the spawn step, that waited
//   for a swap with the level unheld. The controller files them under
//   `lm_late_deferred_by_pool` or a later cause, so this key adds none to its
//   sum. `lm_swap_waits`, `lm_swap_wait_drains`, `lm_longest_swap_wait`: the
//   waits, late or not.
// - `lm_mandatory_missing`: blocks of the camera set not installed after a
//   frame's last drain, drawn or not, in block-frames after the spawn step.
//   It moves before anything is late: it is the lead being spent.
// - `hold_kinds`: per cause, `holds`, `drains`, `longest` and `late`, the
//   block-frames of `lm_late_waiting_on_hold` that waited on one.
// - `shrinks`, `regrows`: each `asked` and `live`, with `frames` from ask to
//   swap for each that went live; `shrink_misfits`, `resizes_withdrawn`.
// - `shrink_layouts`: each drain that evicted for a layout or landed one,
//   `[microseconds, blocks evicted]`.
// - `growths_sized`, `sized_drains`.

use postretro_render_cpu::lightmap_pool::PerPool;
use serde_json::{Value, json};

use super::levers::{Levers, WalkRegion};
use super::pool_mirror::{HoldCause, SizeChangeStats};
use super::report::RunReport;
use super::seam_region::SeamRegion;

/// The region a run switched at, and how its walk crossed it.
#[derive(Debug, Clone)]
pub(super) struct RegionRun {
    pub(super) region: SeamRegion,
    pub(super) entries: u64,
    pub(super) frames_inside: u64,
}

fn layers(of: PerPool<u32>) -> [u32; 2] {
    [of.lightmap, of.mask]
}

/// Frames from ask to swap of each resize that went live.
fn frames(stats: &SizeChangeStats, shrinks: bool) -> Vec<u64> {
    stats
        .runs
        .iter()
        .filter(|run| run.shrinks() == shrinks)
        .filter_map(|run| run.frames())
        .collect()
}

pub(super) fn json(levers: &Levers, report: &RunReport) -> Value {
    let levers = &levers.size_changes;
    let stats = &report.pool.size_changes;
    let region = report.region.as_ref();
    let resized = |shrinks: bool, asked: u64| {
        let frames = frames(stats, shrinks);
        json!({ "asked": asked, "live": frames.len(), "frames": frames })
    };
    let holds: serde_json::Map<String, Value> = HoldCause::ALL
        .into_iter()
        .map(|cause| {
            let tally = stats.hold(cause);
            let figures = json!({
                "holds": tally.holds,
                "drains": tally.drains,
                "longest": tally.longest,
                "late": tally.late,
            });
            (cause.name().to_string(), figures)
        })
        .collect();
    let layouts: Vec<Value> = stats
        .layouts
        .iter()
        .map(|landing| json!([landing.nanos as f64 / 1e3, landing.evicted]))
        .collect();
    json!({
        "growth": levers.growth.map(|growth| growth.name()),
        "region": levers.region.map(WalkRegion::name),
        "creation_frames": levers.creation_frames,
        "window_layers": region.map(|run| layers(run.region.layers)),
        "window_bound": region.map(|run| layers(run.region.bound)),
        "region_entries": region.map(|run| run.entries),
        "region_frames": region.map(|run| run.frames_inside),
        "lm_swap_wait_late": report.awaiting_swap,
        "lm_swap_waits": stats.swap_waits,
        "lm_swap_wait_drains": stats.swap_wait_drains,
        "lm_longest_swap_wait": stats.longest_swap_wait,
        "lm_mandatory_missing": report.mandatory_missing,
        "hold_kinds": holds,
        "shrinks": resized(true, stats.shrinks_asked),
        "regrows": resized(false, stats.regrows_asked),
        "shrink_misfits": stats.misfits,
        "resizes_withdrawn": stats.withdrawn,
        "shrink_layouts": layouts,
        "growths_sized": stats.growths_sized,
        "sized_drains": stats.sized_drains,
    })
}

/// Resizes of one way that went live, and their least, median and most frames.
fn frames_line(stats: &SizeChangeStats, shrinks: bool) -> String {
    let mut frames = frames(stats, shrinks);
    frames.sort_unstable();
    match frames[..] {
        [] => "none went live".to_string(),
        [least, ..] => format!(
            "{} went live, frames from ask to swap {least} to {}, median {}",
            frames.len(),
            frames[frames.len() - 1],
            frames[frames.len() / 2],
        ),
    }
}

pub(super) fn print(report: &RunReport) {
    let stats = &report.pool.size_changes;
    if let Some(run) = &report.region {
        println!(
            "   region: {} cells, window {} cells, bound {:?}, window size {:?} (lightmap, mask); \
             entered {} times, {} frames inside",
            run.region.cells.len(),
            run.region.window_cells,
            layers(run.region.bound),
            layers(run.region.layers),
            run.entries,
            run.frames_inside,
        );
        for (name, shrinks, asked) in [
            ("shrinks", true, stats.shrinks_asked),
            ("regrows", false, stats.regrows_asked),
        ] {
            println!("   {name}: {asked} asked, {}", frames_line(stats, shrinks));
        }
        let evicted = stats.layouts.iter().map(|landing| landing.evicted).max();
        let nanos = stats.layouts.iter().map(|landing| landing.nanos).max();
        println!(
            "   shrink layout drains {} ({} misfits), at most {} blocks evicted and {:.1} us; \
             asks withdrawn {}",
            stats.layouts.len(),
            stats.misfits,
            evicted.unwrap_or(0),
            nanos.unwrap_or(0) as f64 / 1e3,
            stats.withdrawn,
        );
    }
    let holds: Vec<String> = HoldCause::ALL
        .into_iter()
        .map(|cause| (cause, stats.hold(cause)))
        .map(|(cause, tally)| {
            format!(
                "{} {} (longest {}, late {})",
                cause.name(),
                tally.holds,
                tally.longest,
                tally.late
            )
        })
        .collect();
    println!(
        "   holds by cause (drains, late block-frames): {}; swap waits {} (longest {} drains, late \
         {}); camera-set blocks missing {} block-frames",
        holds.join(", "),
        stats.swap_waits,
        stats.longest_swap_wait,
        report.awaiting_swap,
        report.mandatory_missing,
    );
}
