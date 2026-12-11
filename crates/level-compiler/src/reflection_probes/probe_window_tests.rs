// Per-probe capture windows: bytes independent of the window, primary rays per probe, and the stage's peak bounded by workers, not probes.
// See: context/lib/build_pipeline.md §Compiler pipeline step 14 · development_guide.md §1.4 · testing_guide.md §Resource bounds

use std::sync::Arc;

use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::reflection_probes::ReflectionProbesSection;

use super::reflection_probes_test_fixtures::{fluid_volume, up_rect, volumes};
use super::tests::{lit_floor_room, with_inputs_at};
use super::tile::ProbeTile;
use super::*;
use crate::cache::StageCache;
use crate::governor::Governor;
use crate::reporter::StageProgress;

/// `count` separate pools on the lit room's floor, each its own fluid
/// entity and so its own probe, laid out on a grid clear of the walls.
pub(super) fn pools(count: usize) -> EnvironmentVolumesSection {
    const STEPS: [f32; 4] = [-2.5, -1.0, 0.5, 2.0];
    assert!(count <= STEPS.len() * STEPS.len());
    volumes(
        (0..count)
            .map(|i| {
                let (x, z) = (STEPS[i % 4], STEPS[i / 4]);
                fluid_volume(10 + i as u32, &[up_rect(x, z, x + 0.5, z + 0.5, 0.25)])
            })
            .collect(),
    )
}

/// The stage over `count` pools at `tile` under a governor of `permits`.
fn run(count: usize, tile: ProbeTile, permits: usize) -> ReflectionProbeOutcome {
    let room = lit_floor_room([180, 120, 60, 255]);
    let control = BakeControl::new(
        Arc::new(Governor::new(permits, false)),
        &StageProgress::indeterminate(),
    );
    with_inputs_at(&room, &pools(count), tile, |inputs| {
        bake_or_load_reflection_probes(inputs, None, &control).unwrap()
    })
}

fn section(outcome: &ReflectionProbeOutcome) -> &ReflectionProbesSection {
    outcome
        .section
        .as_ref()
        .expect("the pools keep their probes")
}

#[test]
fn the_section_is_byte_identical_whatever_the_window() {
    let one = run(5, ProbeTile::DEFAULT, 1);
    assert_eq!(section(&one).probes.len(), 5);
    for permits in [2, 3, 8] {
        let other = run(5, ProbeTile::DEFAULT, permits);
        assert!(
            section(&one).to_bytes() == section(&other).to_bytes(),
            "{permits} permit(s)"
        );
    }
}

// By counter on a cold build: four rotated-grid primary rays per interior
// texel per probe, at every tile size.
#[test]
fn primary_rays_are_four_per_interior_texel_per_probe_at_each_size() {
    for edge in ProbeTile::AUTHORED {
        let tile = ProbeTile::authored(edge).unwrap();
        let outcome = run(2, tile, 4);
        let probes = section(&outcome).probes.len() as u64;
        let interior = u64::from(tile.interior());
        assert_eq!(
            outcome.primary_rays,
            probes * 4 * interior * interior,
            "{edge}²"
        );
    }
}

/// The stage's peak heap above its inputs, from entry through each probe's
/// entry and summary writes to the section's return, and the encoded
/// section's bytes: `count` pools at 512² under `permits` workers, cold over
/// a fresh cache.
fn peak_at_512(count: usize, permits: usize) -> (usize, usize) {
    let tile = ProbeTile::authored(512).unwrap();
    let room = lit_floor_room([180, 120, 60, 255]);
    let environment = pools(count);
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(permits)
        .build()
        .unwrap();
    let control = BakeControl::new(
        Arc::new(Governor::new(permits, false)),
        &StageProgress::indeterminate(),
    );
    let dir = tempfile::tempdir().unwrap();
    let cache = StageCache::new(dir.path()).unwrap();
    with_inputs_at(&room, &environment, tile, |inputs| {
        pool.install(|| {
            let window = postretro_sim::alloc_probe::PeakWindow::open();
            let outcome = bake_or_load_reflection_probes(inputs, Some(&cache), &control).unwrap();
            let peak = window.peak_above_open();
            let section = outcome.section.expect("the pools keep their probes");
            assert_eq!(section.probes.len(), count);
            assert_eq!(
                cache
                    .probe_part_tally(crate::cache::ProbePart::Entry)
                    .writes,
                count as u64,
                "every probe files its entry"
            );
            assert_eq!(
                cache
                    .probe_part_tally(crate::cache::ProbePart::Records)
                    .writes,
                count as u64,
                "every probe files its records: each in-flight record set is in the peak"
            );
            let classes = [&section.water, &section.world];
            let tiles = classes
                .iter()
                .map(|class| class.colour.len() + class.distances.len())
                .sum::<usize>();
            (peak, tiles)
        })
    })
}

// At 512² the stage holds at most a window of probes' float rows beside the
// encoded section, each probe's entry and record writes included (a probe's
// in-flight records are part of its working set): its peak above its
// inputs stays within workers × one probe's float working set plus the
// section, flat from N to 2N probes and growing with workers. One probe's float working set is measured: the peak
// of one probe at one worker, less its section. 25% margin on each bound.
//   cargo test -p postretro-level-compiler --bin prl-build -- --ignored \
//     the_stage_peak_follows_workers_not_probes --test-threads=1
#[test]
#[ignore = "heavy: 512² captures of up to 16 probes, each run alone in its process"]
fn the_stage_peak_follows_workers_not_probes() {
    postretro_sim::alloc_probe::run_alone_in_process(
        module_path!(),
        "the_stage_peak_follows_workers_not_probes",
        || {
            let (one_peak, one_section) = peak_at_512(1, 1);
            let float_set = one_peak - one_section;
            let report = |label: &str, (peak, section): (usize, usize)| {
                println!(
                    "{label}: peak {:.1} MiB above inputs, section {:.1} MiB",
                    peak as f64 / 1048576.0,
                    section as f64 / 1048576.0
                );
                (peak, section)
            };
            report("1 probe, 1 worker", (one_peak, one_section));
            let bound = |workers: usize, section: usize| {
                ((workers * float_set) as f64 * 1.25) as usize + section
            };
            for workers in [2, 4] {
                let (n_peak, n_section) = report(
                    &format!("8 probes, {workers} workers"),
                    peak_at_512(8, workers),
                );
                let (two_n_peak, two_n_section) = report(
                    &format!("16 probes, {workers} workers"),
                    peak_at_512(16, workers),
                );
                assert!(
                    n_peak <= bound(workers, n_section),
                    "8 probes, {workers} workers"
                );
                assert!(
                    two_n_peak <= bound(workers, two_n_section),
                    "16 probes, {workers} workers"
                );
                // Flat from N to 2N: only the encoded section grows.
                let growth = two_n_peak.saturating_sub(n_peak);
                let section_growth = two_n_section - n_section;
                assert!(
                    growth as f64 <= section_growth as f64 * 1.25 + float_set as f64 * 0.25,
                    "{workers} workers: peak grew {growth} B for {section_growth} B of section"
                );
            }
            let (two, _) = peak_at_512(8, 2);
            let (four, _) = peak_at_512(8, 4);
            assert!(
                four > two,
                "the peak grows with workers: {two} B at 2, {four} B at 4"
            );
        },
    );
}
