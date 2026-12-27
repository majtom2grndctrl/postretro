//! One machine-readable result line per residency walk run, beside the prose report.
//! See: context/lib/rendering_pipeline.md §4

// Every run prints `walk-result {json}` on one line, and appends the same JSON
// line to `POSTRETRO_LIGHTMAP_WALK_RESULTS_OUT` when set, so a script can run
// the matrix as separate interleaved invocations into one file and take
// medians per cell. `POSTRETRO_LIGHTMAP_WALK_TAG` labels an invocation (a
// repeat index, a build name). Matrix keys: prl, walk, reads, sh, cores,
// lead_m, pools, drain_cap_mib, in_hand_cap_mib, slice_count, step_order
// (`pairs-first` or `room-first`, as the lever spells it), drain_budget_us,
// unit_ns and price_scale (each null when unset), planar, modes. `lm_target_units` and
// `lm_target_apply_ns_per_unit` are the play drains' applied target units
// and their wall-clock cost a unit, whatever price the controller was
// charged: the measurement behind the slice allotment. `lm_hold_deferrals`
// counts pairs a held outcome handed back to wait the hold out, the spawn
// step's included: each is a hold waiter, which the walk stop allows one
// drain more.
//
// `late_blocks` is the after-spawn total of drawn blocks still not resident
// after each frame's last drain, in block-frames (deferred + left behind);
// `late_blocks_spawn` is the spawn step's. `sh_late` counts SH visible-miss
// episodes after the spawn step; `sh_late_read_in_flight`,
// `sh_late_held_by_drain_budget` and `sh_late_waiting_on_stream` (the wait's
// bucket) are whole-run episode buckets. `lm_mirror_misses` and
// `sh_mirror_misses` are what only the planar mirror drew while not resident,
// block-frames and episodes: whole-run, and in none of the counts above.
//
// The drain-budget tallies (`budget_tallies`, `drain_tally`) are after the
// spawn step, each with a `_spawn` twin for the spawn step alone:
// - `lm_late_<cause>`: the lightmap controller's drawn-not-resident
//   block-frames by cause, summing to `lm_drawn_not_resident`.
//   `lm_held_frame_uncounted` is the walk's tally past the controller's,
//   summed per frame, and `lm_counted_beyond_walk` the reverse; both are
//   expected 0 (research P9), and the key names are historical.
// - `sh_frames_<cause>`: drawn SH clusters not Sampleable, in cluster-frames,
//   classified on every frame at the frame's first target update.
//   `sh_episodes_<cause>`: SH's episode buckets, each episode filed by its
//   first frame, or by the wait's (`waiting_on_stream`) if any of its
//   frames waited; an after-spawn bucket is negative when spawn-step
//   episodes moved into the wait's after it. Both null with SH off.
// - `drains`, `drains_admitting`, `same_class_cuts` (drains whose cut admits
//   one resource and leaves a same-class item of the other),
//   `drain_admitted_bytes_p95` / `_max` over admitting drains, and
//   `largest_drains`: the five largest by decoded bytes admitted, each with
//   `bytes`, `sh_bytes`, `lightmap_bytes` and `items`. Completed mode counts
//   both of a frame's drains.
//
// `size_change_report` lists the keys of a walk that resizes its pools.

use std::io::Write;

use serde_json::{Value, json};

use super::levers::{Levers, order_name};
use super::modes::{ReadsMode, WalkModes};
use super::report::{RunReport, max_and_p95};
use super::size_change_report;
use crate::streaming::latency_histogram::LatencyHistogram;
use postretro_camera_route::{Walk, WalkKind};

const RESULTS_OUT_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_RESULTS_OUT";
const TAG_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_TAG";

/// Whether this run streamed SH, and why not when asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ShStatus {
    Off,
    On,
    /// Asked for, but the level has no streamed id 50.
    NoId50,
}

impl ShStatus {
    fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
            Self::NoId50 => "no-id50",
        }
    }
}

/// What a run was, beside what it measured.
pub(super) struct RunKeys<'a> {
    pub(super) prl: &'a str,
    pub(super) bake: &'a str,
    pub(super) walk: &'a Walk,
    pub(super) levers: Levers,
    pub(super) modes: &'a WalkModes,
    pub(super) sh: ShStatus,
}

/// The run's result line.
pub(super) fn result_line(keys: &RunKeys<'_>, report: &RunReport) -> Value {
    let pool = &report.pool;
    let (drain_max, drain_p95) = max_and_p95(pool.drain_install_bytes.clone());
    let (play, spawn) = (&report.causes_play, &report.causes_spawn);
    let growths = pool.growths();
    let sh = report.sh.as_ref();
    // In parts: one `json!` this long overflows the macro recursion limit.
    let keys_part = json!({
        "tag": std::env::var(TAG_ENV).unwrap_or_default(),
        "prl": keys.prl,
        "bake": keys.bake,
        "walk": match keys.walk.kind {
            WalkKind::Random => "random",
            WalkKind::FarPointTour => "far-point",
        },
        "reads": match keys.modes.reads {
            ReadsMode::RealTime => "realtime",
            ReadsMode::CompletedReads => "completed",
        },
        "sh": keys.sh.key(),
        "cores": keys.modes.cores.key(),
        "cores_label": keys.modes.cores.label(),
        "lead_m": keys.levers.lead_metres,
        "pools": keys.levers.pools_label(),
        "drain_cap_mib": keys.levers.drain_cap.map(|cap| cap.mib),
        "in_hand_cap_mib": keys.levers.in_hand_cap.map(|cap| cap.mib),
        "slice_count": keys.levers.slice_count.map(|slices| slices.count.get()),
        "step_order": keys.levers.step_order.map(order_name),
        "drain_budget_us": keys.levers.drain_budget.map(|budget| budget.budget_us),
        "unit_ns": keys.levers.drain_budget.map(|budget| budget.unit_ns),
        "price_scale": keys.levers.price_scale.map(|scale| scale.factor),
        "planar": keys.modes.planar,
        "speed_mps": keys.modes.speed,
        "modes": keys.modes.label(),
    });
    let lightmap_part = json!({
        "frames": report.frames,
        "paced_frames": report.paced_frames,
        "wall_s": report.wall.as_secs_f64(),
        "installs": pool.installs,
        "uploads": pool.uploads,
        "install_bytes": pool.install_bytes,
        "payload_hash": pool.payload_hash.finish(),
        "hashed_uploads": pool.payload_hash.uploads(),
        "drain_install_bytes_max": drain_max,
        "drain_install_bytes_p95": drain_p95,
        "late_blocks": play.deferred + play.left_behind,
        "late_deferred": play.deferred,
        "late_left_behind": play.left_behind,
        "late_blocks_spawn": spawn.deferred + spawn.left_behind,
        "pool_growths": growths,
        "pool_deferred": pool.deferred,
        "pool_evictions": pool.evictions,
        "pool_refusals": pool.refusals,
        "pool_failed": pool.failed,
        "physical_reads": report.physical_reads,
        "issuer_reads": report.issuer_busy.reads,
        "issuer_busy_p95_ms": report.issuer_busy.p95_ms,
        "issuer_busy_max_ms": report.issuer_busy.max_ms,
        "issuer_busy_total_ms": report.issuer_busy.total_ms,
    });
    let sh_part = json!({
        "sh_late": sh.map(|sh| sh.late_after_spawn()),
        "sh_late_spawn": sh.map(|sh| sh.spawn_misses),
        "sh_installs": sh.map(|sh| sh.counters.installs),
        "sh_late_read_in_flight": sh.map(|sh| sh.counters.miss_buckets.read_in_flight),
        "sh_late_held_by_drain_budget":
            sh.map(|sh| sh.counters.miss_buckets.held_by_drain_budget),
        "sh_late_waiting_on_stream": sh.map(|sh| sh.counters.miss_buckets.waiting_on_stream),
        "sh_mirror_misses": sh.map(|sh| sh.counters.mirror_misses),
        "sh_max_drain_decoded_bytes": sh.map(|sh| sh.counters.max_drain_decoded_bytes),
    });
    let sh_workers = sh.and_then(|sh| sh.workers);
    let quantiles = |histogram: Option<&LatencyHistogram>| {
        histogram.map(|h| [h.quantile_ms(0.5), h.quantile_ms(0.95), h.max_ms()])
    };
    let decode_part = json!({
        "lightmap_decode_queue_wait_ms": quantiles(Some(&report.lightmap_decode.queue_wait)),
        "lightmap_decode_ms": quantiles(Some(&report.lightmap_decode.decode_time)),
        "lightmap_decodes": report.lightmap_decode.decode_time.samples(),
        "sh_decode_queue_wait_ms": quantiles(sh_workers.as_ref().map(|w| &w.decode_queue_wait)),
        "sh_decode_ms": quantiles(sh_workers.as_ref().map(|w| &w.decode_latency)),
        "sh_read_ms": quantiles(sh_workers.as_ref().map(|w| &w.read_latency)),
    });
    let counters = report.counters.unwrap_or_default();
    let budget_part = json!({
        "lm_mirror_misses": counters.mirror_misses,
        "lm_holds": counters.holds,
        "lm_hold_deferrals": counters.hold_deferrals,
        "lm_longest_hold_frames": counters.longest_hold_frames,
        "lm_holds_past_ceiling": counters.holds_past_ceiling,
        "lm_resize_holds_past_ceiling": counters.resize_holds_past_ceiling,
        "lm_growth_waits": counters.growth_waits,
        "lm_longest_growth_wait_frames": counters.longest_growth_wait_frames,
        "lm_growth_waits_past_ceiling": counters.growth_waits_past_ceiling,
        "lm_cut_pairs": counters.cut_pairs,
        "lm_cut_again": counters.cut_again,
        "lm_band_cuts": counters.band_cuts,
        "lm_cut_to_waiter": counters.cut_to_waiter,
        "lm_longest_cut_wait_frames": counters.longest_cut_wait_frames,
        "lm_cut_waits_past_ceiling": counters.cut_waits_past_ceiling,
        "lm_step_ns": pool.step_ns,
        "lm_step_units": pool.step_units,
        "lm_step_ns_per_unit": pool.ns_per_unit(),
        "lm_target_units": pool.target_units,
        "lm_target_apply_wall_ns": pool.target_apply_wall_ns,
        "lm_target_apply_ns_per_unit": pool.target_apply_ns_per_unit(),
        "lm_largest_target_slice": pool.largest_target_slice,
    });
    let tallies_part = Value::Object(report.tallies.json(sh));
    let mut line = serde_json::Map::new();
    for part in [
        keys_part,
        lightmap_part,
        sh_part,
        decode_part,
        budget_part,
        tallies_part,
        size_change_report::json(&keys.levers, report),
    ] {
        if let Value::Object(fields) = part {
            line.extend(fields);
        }
    }
    Value::Object(line)
}

/// The prose lines for this task's instruments, then the result line, printed
/// and appended to the results file when one is named.
pub(super) fn print_instruments(keys: &RunKeys<'_>, report: &RunReport) {
    let pool = &report.pool;
    println!(
        "   payload hash {} over {} uploads (preload included); installs {}, late blocks after \
         spawn {} (deferred {}, left behind {})",
        pool.payload_hash.finish(),
        pool.payload_hash.uploads(),
        pool.installs,
        report.causes_play.deferred + report.causes_play.left_behind,
        report.causes_play.deferred,
        report.causes_play.left_behind,
    );
    println!("   issuer: {}", report.issuer_busy.line());
    let counters = report.counters.unwrap_or_default();
    let per_unit = pool
        .ns_per_unit()
        .map(|ns| ns.map_or_else(|| "-".to_string(), |ns| format!("{ns:.0}")));
    let mut drain_units = pool.drain_units.clone();
    drain_units.sort_unstable();
    let at = |q: f64| {
        drain_units
            .get(((drain_units.len() as f64 - 1.0) * q).round() as usize)
            .copied()
            .unwrap_or(0)
    };
    println!(
        "   drain steps (waiters, placement, room holding, clearing): ns per unit {}; units {:?}; \
         units a drain that took any, median {} p95 {} max {} over {} drains; holds {} (longest \
         {} frames); cut pairs {} ({} again, {} to waiters, longest wait {} frames, {} past \
         ceiling), band cuts {}",
        per_unit.join(" / "),
        pool.step_units,
        at(0.5),
        at(0.95),
        at(1.0),
        drain_units.len(),
        counters.holds,
        counters.longest_hold_frames,
        counters.cut_pairs,
        counters.cut_again,
        counters.cut_to_waiter,
        counters.longest_cut_wait_frames,
        counters.cut_waits_past_ceiling,
        counters.band_cuts,
    );
    println!(
        "   target units applied: {} in play, wall {} ns a unit, at most {} a drain; preload {} \
         at {} ns a unit",
        pool.target_units,
        pool.target_apply_ns_per_unit()
            .map_or_else(|| "-".to_string(), |ns| format!("{ns:.1}")),
        pool.largest_target_slice,
        pool.preload_target_units,
        (pool.preload_target_units > 0)
            .then_some(pool.preload_target_apply_wall_ns as f64 / pool.preload_target_units as f64)
            .map_or_else(|| "-".to_string(), |ns| format!("{ns:.1}")),
    );
    println!(
        "   lightmap decode: queue wait {}; decode {}",
        report.lightmap_decode.queue_wait.summary(),
        report.lightmap_decode.decode_time.summary(),
    );
    match (&report.sh, keys.sh) {
        (Some(sh), _) => println!("   SH on: {}", sh.line()),
        (None, ShStatus::NoId50) => {
            println!("   SH requested but the level has no streamed id 50: SH off")
        }
        (None, _) => println!("   SH off"),
    }
    report.tallies.print(report.sh.as_ref());
    size_change_report::print(report);
    let line = result_line(keys, report);
    println!("walk-result {line}");
    if let Ok(path) = std::env::var(RESULTS_OUT_ENV) {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap_or_else(|why| panic!("open {RESULTS_OUT_ENV} {path}: {why}"));
        writeln!(file, "{line}").expect("append the result line");
    }
}

#[cfg(test)]
mod tests {
    use super::super::cores::Cores;
    use super::super::levers::{
        DEFAULT_LEVERS, SizeChangeLevers, WalkGrowth, WalkRegion, parse_drain_cap,
        parse_in_hand_cap, parse_price_scale, parse_slice_count, parse_step_order,
    };
    use super::super::modes::Projection;
    use super::super::sh_walk::ShRunStats;
    use super::*;
    use crate::lightmap_streaming::controller::LightmapResidencyCounters;
    use crate::sh_streaming::controller::ShResidencyCounters;

    fn line_with(levers: Levers) -> Value {
        line_of(levers, &RunReport::default())
    }

    fn line_of(levers: Levers, report: &RunReport) -> Value {
        let walk = Walk {
            kind: WalkKind::FarPointTour,
            cells: Vec::new(),
            teleport: Vec::new(),
            dwell: Vec::new(),
            travel_yaw: Vec::new(),
            seed: postretro_camera_route::WALK_SEED,
        };
        let modes = WalkModes {
            projection: Projection::default(),
            pitch: 0.0,
            pitch_degrees: 0.0,
            reads: ReadsMode::CompletedReads,
            speed: None,
            record_out: None,
            record_in: None,
            planar: false,
            sh: false,
            cores: Cores::Machine,
        };
        let keys = RunKeys {
            prl: "level.prl",
            bake: "bake",
            walk: &walk,
            levers,
            modes: &modes,
            sh: ShStatus::Off,
        };
        result_line(&keys, report)
    }

    // What only the mirror drew is in neither stream's late counts, so the
    // line has to carry it on its own.
    #[test]
    fn result_line_carries_each_streams_mirror_misses_and_null_for_sh_when_off() {
        let off = line_with(DEFAULT_LEVERS);
        assert_eq!(off["lm_mirror_misses"], json!(0));
        assert_eq!(off["sh_mirror_misses"], Value::Null);

        let report = RunReport {
            counters: Some(LightmapResidencyCounters {
                mirror_misses: 7,
                ..Default::default()
            }),
            sh: Some(ShRunStats {
                counters: ShResidencyCounters {
                    mirror_misses: 3,
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..RunReport::default()
        };
        let line = line_of(DEFAULT_LEVERS, &report);
        assert_eq!(line["lm_mirror_misses"], json!(7));
        assert_eq!(line["sh_mirror_misses"], json!(3));
    }

    // Tagged results tell a capped run from a production one.
    #[test]
    fn result_line_carries_the_drain_cap_and_null_at_production() {
        assert_eq!(line_with(DEFAULT_LEVERS)["drain_cap_mib"], Value::Null);
        let capped = Levers {
            drain_cap: Some(parse_drain_cap("16").unwrap()),
            ..DEFAULT_LEVERS
        };
        assert_eq!(line_with(capped)["drain_cap_mib"], json!(16.0));
    }

    #[test]
    fn result_line_carries_the_in_hand_cap_and_null_at_production() {
        assert_eq!(line_with(DEFAULT_LEVERS)["in_hand_cap_mib"], Value::Null);
        let capped = Levers {
            in_hand_cap: Some(parse_in_hand_cap("64").unwrap()),
            ..DEFAULT_LEVERS
        };
        let line = line_with(capped);
        assert_eq!(line["in_hand_cap_mib"], json!(64.0));
        assert_eq!(line["drain_cap_mib"], Value::Null);
    }

    // The sweep helper reads each run's price scale back from its line.
    #[test]
    fn result_line_carries_the_price_scale_and_null_at_production() {
        assert_eq!(line_with(DEFAULT_LEVERS)["price_scale"], Value::Null);
        let scaled = Levers {
            price_scale: Some(parse_price_scale("0.95").unwrap()),
            ..DEFAULT_LEVERS
        };
        assert_eq!(line_with(scaled)["price_scale"], json!(0.95));
    }

    #[test]
    fn result_line_spells_the_step_order_as_the_lever_does() {
        assert_eq!(line_with(DEFAULT_LEVERS)["step_order"], Value::Null);
        let room_first = Levers {
            step_order: Some(parse_step_order("room-first").unwrap()),
            ..DEFAULT_LEVERS
        };
        assert_eq!(line_with(room_first)["step_order"], json!("room-first"));
    }

    // The sweep helper reads each run's slice count back from its line.
    #[test]
    fn result_line_carries_the_slice_count_and_null_at_production() {
        assert_eq!(line_with(DEFAULT_LEVERS)["slice_count"], Value::Null);
        let sliced = Levers {
            slice_count: Some(parse_slice_count("224").unwrap()),
            ..DEFAULT_LEVERS
        };
        assert_eq!(line_with(sliced)["slice_count"], json!(224));
    }

    // A resized walk's line names its levers; an unset one's are null.
    #[test]
    fn result_line_carries_the_size_change_levers_and_null_when_unset() {
        let unset = line_with(DEFAULT_LEVERS);
        for key in ["growth", "region", "creation_frames", "window_layers"] {
            assert_eq!(unset[key], Value::Null, "{key}");
        }
        assert_eq!(unset["shrinks"]["asked"], json!(0));
        assert_eq!(unset["hold_kinds"]["repack"]["holds"], json!(0));
        let resized = Levers {
            size_changes: SizeChangeLevers {
                growth: Some(WalkGrowth::Unheld),
                region: Some(WalkRegion {
                    cell: 7,
                    metres: 24.0,
                    at_bound: true,
                }),
                creation_frames: Some(6),
            },
            ..DEFAULT_LEVERS
        };
        let line = line_with(resized);
        assert_eq!(line["growth"], json!("unheld"));
        assert_eq!(line["region"], json!("7:24:bound"));
        assert_eq!(line["creation_frames"], json!(6));
    }
}
