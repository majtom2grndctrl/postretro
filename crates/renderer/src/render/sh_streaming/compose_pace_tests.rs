//! The pace through the real install, planning, commit and promotion path,
//! with no device.

use std::collections::BTreeSet;
use std::time::Duration;

use super::super::contributing_rows_tests::{Frame, Harness, Planned};
use super::super::drain_limits::{DrainBudget, DrainCeilings, DrainLimits};
use super::super::install_tests::SyntheticMap;
use super::*;
use postretro_level_format::sh_held_compose::{HeldComposeWork, HeldShLevel};

impl ShResidencyState {
    /// Whether the rows `weights` leave stale are counted: the static lights'
    /// weights as last observed.
    pub(in crate::render) fn counts_rows_stale_by(&self, weights: &[f32]) -> bool {
        self.compose_planner.last_saw_static(weights)
    }
}

/// Compose passes a row of these maps is resident in.
const PASSES: usize = 3;

/// `count` clusters, cluster `n` holding affinity row `n` alone, which
/// composes in all three passes.
fn row_clusters(count: u32) -> SyntheticMap {
    SyntheticMap::new([4 * count, 4, 4], [1, 1, 1])
}

/// `map` held, `clusters` landed on it in that order.
fn held(map: SyntheticMap, clusters: &[u32]) -> Harness {
    let mut level = Harness::new(map);
    level.state.hold_compose();
    level.state.frame_held();
    for &cluster in clusters {
        level.install(cluster);
    }
    level
}

fn in_every_pass(rows: &[u32]) -> Planned {
    [rows.to_vec(), rows.to_vec(), rows.to_vec()]
}

fn sampleable(level: &Harness) -> Vec<u32> {
    level.state.sampleable.iter().copied().collect()
}

#[test]
fn a_held_frame_composes_whole_clusters_in_landing_order_up_to_its_cap() {
    let mut level = held(row_clusters(5), &[3, 0, 4, 1, 2]);
    for (rows, left) in [(&[0, 3][..], 3), (&[1, 4], 1), (&[2], 0)] {
        assert_eq!(level.held_frame(8, Frame::idle()), in_every_pass(rows));
        let pace = &level.state.compose_pace;
        assert_eq!(pace.first_time_row_passes(), 3 * rows.len());
        assert_eq!(pace.rows_left(), left);
    }
    assert_eq!(level.held_frame(8, Frame::idle()), Planned::default());
}

#[test]
fn a_cap_below_one_rows_passes_still_composes_a_row_a_frame() {
    let mut level = held(row_clusters(2), &[0, 1]);
    assert_eq!(level.held_frame(1, Frame::idle()), in_every_pass(&[0]));
    assert_eq!(level.held_frame(1, Frame::idle()), in_every_pass(&[1]));
}

/// A brick under a scaled node samples the tile its writer row composes. A
/// frame with room for a row and its writer moves on to the next row.
#[test]
fn a_held_frame_composes_a_row_with_the_node_writer_its_tile_needs() {
    let map = SyntheticMap::new([16, 8, 8], [2, 2, 2])
        .with_density_levels(&[1, 1])
        .with_node_scales(&[1, 1]);
    let rows = map.row_count();
    let mut level = held(map, &[0, 1]);
    let mut composed = BTreeSet::new();
    let mut frames = 0;
    while composed.len() < rows as usize {
        let planned = level.held_frame(2 * PASSES, Frame::idle());
        let row_passes: usize = planned.iter().map(Vec::len).sum();
        assert!(row_passes <= 2 * PASSES, "the writers count: {planned:?}");
        let [indirect, ..] = planned;
        for &row in &indirect {
            let writer = level.state.sample_region_index.writer_row(row).unwrap();
            assert!(writer.is_none_or(|writer| indirect.contains(&writer)));
        }
        let before = composed.len();
        composed.extend(indirect);
        assert!(composed.len() > before, "every frame gets on");
        level.promote();
        let done = |cluster: &u32| {
            let own = level.map.cluster_rows(*cluster);
            own.iter().all(|row| composed.contains(row))
        };
        assert_eq!(
            sampleable(&level),
            [0, 1].iter().copied().filter(done).collect::<Vec<_>>()
        );
        frames += 1;
    }
    assert!(frames > 2, "the cap spreads them");
    assert_eq!(
        level.held_frame(2 * PASSES, Frame::idle()),
        Planned::default()
    );
}

/// Its compose epoch arrives with the frame's first row; the cluster waits
/// for its last.
#[test]
fn a_held_cluster_turns_sampleable_only_once_all_its_rows_composed() {
    let map = SyntheticMap::new([16, 4, 4], [2, 1, 1]);
    let mut level = held(map, &[0, 1]);
    level.promote();
    assert_eq!(sampleable(&level), [0u32; 0], "nothing composed");
    for sampled in [&[][..], &[0], &[0], &[0, 1]] {
        level.held_frame(3, Frame::idle());
        level.promote();
        assert_eq!(sampleable(&level), sampled);
    }
}

/// A row that changes again before the cluster turned sampleable holds it back
/// again, wherever in the cluster it lies.
#[test]
fn a_held_cluster_waits_again_for_a_composed_row_that_changed() {
    let map = SyntheticMap::new([16, 4, 4], [4, 1, 1]);
    let mut level = held(map, &[0]);
    level.held_frame(2 * PASSES, Frame::idle());
    level.held_frame(PASSES, Frame::idle());
    level.state.indirect_dirty_rows.insert(0);
    for sampled in [&[][..], &[], &[0]] {
        level.promote();
        assert_eq!(sampleable(&level), sampled);
        level.held_frame(PASSES, Frame::idle());
    }
}

/// A held level drains on the time another level left, which owes no step its
/// first record: a check that walked the cluster would spend it all, every
/// drain, and the settle would never end.
#[test]
fn a_cluster_of_any_size_turns_sampleable_on_the_time_another_level_left() {
    const ROWS: usize = 256;
    const TAKEN: usize = 32;
    let map = SyntheticMap::new([4 * ROWS as u32, 4, 4], [ROWS as u32, 1, 1]);
    let mut level = held(map, &[0]);
    let left = Duration::from_nanos(2 * TAKEN as u64);
    let (limits, clock) = DrainLimits::on_test_clock(DrainCeilings::UNLIMITED, left, 0);
    clock.row_ns.store(1, std::sync::atomic::Ordering::Relaxed);
    level.state.limits = limits;
    for frame in 1..=ROWS / TAKEN {
        assert!(sampleable(&level).is_empty(), "frame {frame}");
        level.held_frame(PASSES * TAKEN, Frame::idle());
        level.state.budget = DrainBudget::leftover(&level.state.limits);
        level.promote();
    }
    assert_eq!(sampleable(&level), [0]);
}

/// P109: a held frame composes a row once. What a light moves meanwhile goes
/// to the frame that samples it.
#[test]
fn a_held_level_leaves_a_lights_change_to_the_first_frame_that_draws_it() {
    let map = row_clusters(3).with_empty_rows(INDIRECT_DELTA_ID, &[1]);
    let mut level = held(map, &[0, 1, 2]);
    let lit = Frame::animated_bounce();
    assert_eq!(level.held_frame(9, lit.clone()), in_every_pass(&[0, 1, 2]));
    level.promote();
    assert_eq!(level.held_frame(9, lit.clone()), Planned::default());
    level.state.enter_play();
    assert_eq!(level.frame(lit), [vec![0, 2], vec![], vec![]]);
    assert_eq!(level.state.compose_pace.first_time_row_passes(), 0);
}

/// A light-term change stales every row at once, so held frames leave it whole
/// to the frame that samples them.
#[test]
fn a_held_level_leaves_a_light_term_change_to_the_first_frame_that_draws_it() {
    let mut level = held(row_clusters(3), &[0, 1, 2]);
    level.held_frame(9, Frame::idle());
    level.promote();
    let dimmed = Frame::idle().without_static_bounce();
    let held = level.held_frame(9, dimmed.clone());
    assert_eq!(held, Planned::default());
    level.state.enter_play();
    assert_eq!(level.frame(dimmed), in_every_pass(&[0, 1, 2]));
}

/// The one static light reaches every row, in the static pass and through it
/// the animated one: two passes a row, and none of the bounce's.
fn reweighed(rows: impl IntoIterator<Item = u32>) -> Planned {
    let rows: Vec<u32> = rows.into_iter().collect();
    [vec![], rows.clone(), rows]
}

/// Every one of `rows` rows composed at weight zero.
fn composed_unpromoted(rows: u32) -> Harness {
    let all: Vec<u32> = (0..rows).collect();
    let mut level = held(row_clusters(rows), &all);
    level.held_frame(PASSES * rows as usize, Frame::idle());
    level.promote();
    level
}

#[test]
fn a_held_frame_composes_waiting_rows_then_those_a_weight_left_stale() {
    let mut level = held(row_clusters(5), &[0, 1, 2, 3, 4]);
    let lit = Frame::weighed(1.0);
    assert_eq!(level.held_frame(6, Frame::idle()), in_every_pass(&[0, 1]));
    assert_eq!(level.held_frame(6, lit.clone()), in_every_pass(&[2, 3]));
    // The last waiting row leaves room for one of the stale two.
    let mut mixed = in_every_pass(&[4]);
    mixed[1] = vec![0, 4];
    mixed[2] = vec![0, 4];
    assert_eq!(level.held_frame(6, lit.clone()), mixed);
    assert_eq!(level.held_frame(6, lit.clone()), reweighed([1]));
    assert_eq!(level.held_frame(6, lit.clone()), Planned::default());
    level.promote();
    level.state.enter_play();
    assert_eq!(
        level.frame(lit),
        Planned::default(),
        "drawn, nothing is left"
    );
}

// Regression: each new weight put the rows just composed at the front again,
// so the last ones never composed while a light faded.
#[test]
fn a_weight_that_moves_every_frame_reaches_every_row_in_turn() {
    let mut level = composed_unpromoted(5);
    for turn in 0..10 {
        let weight = 0.05 * (turn + 1) as f32;
        let planned = level.held_frame(2, Frame::weighed(weight));
        assert_eq!(planned, reweighed([turn % 5]));
    }
}

/// The light goes off again: its rows change back, once.
#[test]
fn a_held_level_is_ready_for_a_swap_once_its_stale_rows_fit_one_frame() {
    let rows = SWAP_ROW_PASSES as u32;
    let mut level = composed_unpromoted(rows);
    assert!(level.state.reweighed_rows_fit_a_swap());
    for weight in [1.0, 0.0] {
        let mut took = Vec::new();
        for (cap, left) in [
            (SWAP_ROW_PASSES, rows / 2),
            (SWAP_ROW_PASSES - 2, 1),
            (SWAP_ROW_PASSES, 0),
        ] {
            let [indirect, direct, animated] = level.held_frame(cap, Frame::weighed(weight));
            assert_eq!((indirect, &direct), (vec![], &animated));
            took.extend(direct);
            assert_eq!(took.len() as u32, rows - left);
            assert!(level.state.reweighed_rows_fit_a_swap(), "{left} are left");
        }
        took.sort_unstable();
        assert_eq!(took, (0..rows).collect::<Vec<_>>(), "each once");
    }
    // One row past what a swap frame takes.
    let mut level = composed_unpromoted(rows / 2 + 1);
    level.state.observe_light_weights(&[1.0], &[]);
    assert!(!level.state.reweighed_rows_fit_a_swap());
    level.held_frame(2, Frame::weighed(1.0));
    assert!(level.state.reweighed_rows_fit_a_swap());
}

/// A light that goes on and off as fast as sticky time lets one, over many
/// times the rows a held frame composes: every spell still ends ready.
#[test]
fn a_light_that_flips_as_fast_as_it_can_does_not_hold_a_large_level_off() {
    let spell = (super::super::super::promotion_lifecycle::STICKY_SECONDS * 60.0) as usize;
    let rows = 10 * HELD_ROW_PASSES_BESIDE as u32;
    let mut level = composed_unpromoted(rows);
    for (turn, weight) in [1.0, 0.0, 1.0, 0.0].into_iter().enumerate() {
        let mut ready = 0;
        for _ in 0..spell {
            let took = level.held_frame(HELD_ROW_PASSES_BESIDE, Frame::weighed(weight));
            let row_passes: usize = took.iter().map(Vec::len).sum();
            assert!(row_passes <= HELD_ROW_PASSES_BESIDE);
            ready += usize::from(level.state.reweighed_rows_fit_a_swap());
        }
        // Twenty frames of rows, the last of which a swap frame may take.
        assert_eq!(ready, spell - 18, "turn {turn}");
    }
}

/// Every resident row's work, once a level is published with rows left over.
fn published_with_rows_left(clusters: u32, composed: usize) -> Harness {
    let all: Vec<u32> = (0..clusters).collect();
    let mut level = held(row_clusters(clusters), &all);
    level.held_frame(3 * composed, Frame::idle());
    level.promote();
    assert_eq!(sampleable(&level).len(), composed);
    level.state.enter_play();
    level
}

/// P110.
#[test]
fn a_level_published_unsettled_composes_what_is_left_under_the_cap() {
    let clusters = HELD_ROW_PASSES_BESIDE as u32;
    let mut level = published_with_rows_left(clusters, 2);
    let cap = HELD_ROW_PASSES_BESIDE / 3;
    assert_eq!(level.frame(Frame::idle()), Planned::default());
    let mut left = clusters as usize - 2;
    let mut frames = 0;
    while left > 0 {
        let planned = level.frame(Frame::idle());
        let rows = left.min(cap);
        assert!(planned.iter().all(|pass| pass.len() == rows));
        left -= rows;
        let pace = &level.state.compose_pace;
        assert_eq!(pace.rows_left(), left);
        let first = pace.first_time_row_passes();
        assert_eq!(first, 3 * rows);
        assert!(first <= HELD_ROW_PASSES_BESIDE);
        level.promote();
        assert_eq!(sampleable(&level).len(), clusters as usize - left);
        frames += 1;
    }
    assert_eq!(frames, 3, "the leftovers take more than one frame");
    assert_eq!(level.frame(Frame::idle()), Planned::default());
}

// Regression: clusters landing in play waited behind the leftovers, and while
// one landed each frame the level never got past them.
#[test]
fn a_cluster_placed_after_the_publish_composes_in_the_frame_it_lands() {
    let cap = HELD_ROW_PASSES_BESIDE / PASSES;
    let left = 2 * cap as u32;
    let leftovers: Vec<u32> = (0..left).collect();
    let mut level = held(row_clusters(left + 3), &leftovers);
    level.state.enter_play();
    assert_eq!(level.frame(Frame::idle()), Planned::default());
    for (landed, beside) in (left..).zip([cap, cap, 0]) {
        level.install(landed);
        let [indirect, ..] = level.frame(Frame::idle());
        assert!(indirect.contains(&landed), "{landed}");
        assert_eq!(indirect.len(), beside + 1, "the leftovers keep to the cap");
        level.promote();
        assert!(sampleable(&level).contains(&landed), "{landed}");
    }
    assert_eq!(level.state.compose_pace.phase, ComposePhase::Playing);
}

#[test]
fn the_leftovers_a_frame_reads_compose_first() {
    let cap = HELD_ROW_PASSES_BESIDE as u32 / PASSES as u32;
    let mut level = published_with_rows_left(2 * cap, 0);
    level.frame(Frame::idle());
    let read = 2 * cap - 1;
    let [mut indirect, ..] = level.frame(Frame::idle().gate(&[read]));
    indirect.sort_unstable();
    let expected: Vec<u32> = (0..cap - 1).chain([read]).collect();
    assert_eq!(indirect, expected);
}

#[test]
fn a_level_plays_only_once_the_compose_of_its_last_leftover_held() {
    let mut level = published_with_rows_left(2, 1);
    level.frame(Frame::idle());
    for _ in 0..2 {
        assert_eq!(level.plan(Frame::idle()), in_every_pass(&[1]));
        level.state.compose_pace.refuse();
        level.promote();
        assert_eq!(sampleable(&level), [0]);
        assert_ne!(level.state.compose_pace.phase, ComposePhase::Playing);
    }
    assert_eq!(level.frame(Frame::idle()), in_every_pass(&[1]));
    level.promote();
    assert_eq!(sampleable(&level), [0, 1]);
    assert_eq!(level.frame(Frame::idle()), Planned::default());
    assert_eq!(level.state.compose_pace.phase, ComposePhase::Playing);
}

/// P25: only a frame that draws counts as the commit's.
#[test]
fn a_commit_frame_with_no_surface_leaves_its_part_to_the_next() {
    let mut level = published_with_rows_left(3, 1);
    let moved = Frame::animated_bounce();
    level.frame(moved.skipped());
    let drawn = level.frame(Frame::idle());
    assert_eq!(drawn[0], [0], "the skipped frame's light change");
    assert_eq!(level.state.compose_pace.first_time_row_passes(), 0);
    assert_eq!(level.frame(Frame::idle()), in_every_pass(&[1, 2]));
}

#[test]
fn an_unsettled_levels_sampled_row_composes_at_once_whatever_the_cap() {
    let clusters = HELD_ROW_PASSES_BESIDE as u32;
    let mut level = published_with_rows_left(clusters, clusters as usize);
    level.state.indirect_dirty_rows.extend(0..clusters);
    let [indirect, ..] = level.frame(Frame::idle());
    assert_eq!(indirect.len(), clusters as usize);
}

/// A scaled node's writer composes the tile every brick under the node reads.
#[test]
fn a_node_writers_row_is_sampled_wherever_the_node_is_read() {
    let map = SyntheticMap::new([8, 8, 8], [2, 2, 2])
        .with_density_levels(&[1])
        .with_node_scales(&[1]);
    let rows = map.row_count();
    let mut level = held(map, &[0]);
    level.state.sampled_words.fill(0);
    let grid = level.state.grid_dimensions;
    let writer = level.state.sample_region_index.writer_row(0).unwrap();
    let writer = writer.expect("the node has a writer");
    let other = (0..rows).find(|&row| row != writer).unwrap();
    let read = row_probes(grid, other).next().unwrap();
    for (word, sampled) in [(0, false), (1, true)] {
        level.state.sampled_words[read as usize] = word;
        assert_eq!(level.state.row_is_sampled(writer).unwrap(), sampled);
        for row in (0..rows).filter(|&row| row != writer) {
            let own = level.state.row_is_sampled(row).unwrap();
            assert_eq!(own, sampled && row == other, "{row}");
        }
    }
}

#[test]
fn play_composes_every_new_row_at_once() {
    let clusters = HELD_ROW_PASSES_BESIDE as u32;
    let mut level = Harness::new(row_clusters(clusters));
    level.state.enter_play();
    for frame in 0..2 {
        level.frame(Frame::idle());
        assert_eq!(level.state.compose_pace.rows_left(), 0, "{frame}");
    }
    for cluster in 0..clusters {
        level.install(cluster);
    }
    let rows: Vec<u32> = (0..clusters).collect();
    assert_eq!(level.frame(Frame::idle()), in_every_pass(&rows));
}

/// A sampled row's storage changed past what a held frame may compose: the
/// settle is behind until a later one caught up.
#[test]
fn a_held_level_is_behind_while_a_sampled_row_waits() {
    let mut level = held(row_clusters(3), &[0, 1, 2]);
    level.held_frame(9, Frame::idle());
    level.promote();
    assert!(!level.state.held_rows_behind());
    level.state.indirect_dirty_rows.extend([0, 1, 2]);
    for behind in [true, false] {
        level.held_frame(6, Frame::idle());
        assert_eq!(level.state.held_rows_behind(), behind);
    }
}

#[test]
fn an_unpublished_level_no_frame_was_told_to_light_brings_no_cluster() {
    let mut level = Harness::new(row_clusters(1));
    level.state.hold_compose();
    level.install(0);
    let brings = |level: &Harness| level.state.a_cluster_will_turn_sampleable(|_| true);
    assert!(!brings(&level));
    level.state.frame_held();
    assert!(brings(&level));
}

/// The build prints `HeldShLevel::compose_work`. For the same clusters landing
/// in the same order, a held level composes those rows in those frames.
#[test]
fn a_held_level_composes_the_rows_and_frames_the_build_counts() {
    let plain = || SyntheticMap::new([64, 16, 8], [2, 2, 1]);
    let boxes = |level: u8, scale: u8| {
        let map = SyntheticMap::new([64, 16, 8], [2, 2, 2]);
        let count = map.cluster_count() as usize;
        map.with_density_levels(&vec![level; count])
            .with_node_scales(&vec![scale; count])
    };
    let maps = [
        ("every pass", plain()),
        ("no animated light", plain().without_animated_direct()),
        ("a direct base alone", plain().direct_base_only()),
        (
            "shared and partial rows",
            plain()
                .with_halo_brick(0, 9)
                .with_sparse_row_home(3, 5)
                .with_moved_probes(0..32, 7),
        ),
        ("nodes over several bricks", boxes(1, 1)),
    ];
    for (name, map) in maps {
        let clusters: Vec<u32> = (0..map.cluster_count()).rev().collect();
        let base = map.base();
        let sources = map.sources();
        let mut level = held(map, &clusters);
        let counted = HeldShLevel {
            directory: &level.map.directory(),
            grid_dimensions: base.grid_dimensions,
            probes: &base.probes,
            direct_base: sources.direct.is_some(),
            passes: ShDirectPasses {
                direct: sources.direct_delta.is_some() || sources.animated_direct_delta.is_some(),
                animated: sources.animated_direct_delta.is_some(),
            },
        }
        .compose_work(&clusters)
        .unwrap();

        let mut rows = BTreeSet::new();
        let mut composed = HeldComposeWork::default();
        loop {
            let planned = level.held_frame(HELD_ROW_PASSES_BESIDE, Frame::idle());
            let row_passes: usize = planned.iter().map(Vec::len).sum();
            if row_passes == 0 {
                break;
            }
            composed.row_passes += row_passes;
            composed.frames += 1;
            rows.extend(planned.into_iter().flatten());
        }
        composed.rows = rows.len();
        assert_eq!(composed, counted, "{name}");
        assert!(composed.frames > 1, "{name}: the cap spreads them");
        level.promote();
        assert_eq!(sampleable(&level).len(), clusters.len(), "{name}");
    }
}

/// Every production source under `dir`, a workspace path.
fn sources(dir: &str) -> Vec<(std::path::PathBuf, String)> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut dirs = vec![root.join(dir)];
    let mut found = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).expect("a source directory") {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                dirs.push(path);
            } else if name.ends_with(".rs") && !name.contains("test") {
                let source = std::fs::read_to_string(&path).unwrap();
                found.push((path, source));
            }
        }
    }
    found
}

/// One place promotes a cluster, behind the compose it waits on, and nothing
/// marks a row as owed one or takes a promotion back.
#[test]
fn no_source_promotes_a_cluster_ahead_of_its_compose() {
    let streaming = sources("crates/renderer/src/render/sh_streaming");
    let naming = |needle: &str| -> Vec<(String, usize)> {
        let named = streaming.iter().filter_map(|(path, source)| {
            let count = source.matches(needle).count();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (count > 0).then_some((name, count))
        });
        named.collect()
    };
    let rows = |count| [("rows.rs".to_owned(), count)];
    assert_eq!(naming("word_changes.promoted("), rows(1));
    assert_eq!(naming("!self.may_promote(installed)"), rows(1));
    for dir in [
        "crates/renderer/src",
        "crates/level-loader/src/sh_stream",
        "crates/postretro/src/sh_streaming",
        "crates/postretro/src/session",
    ] {
        for (path, source) in sources(dir) {
            for word in ["owed_row", "withdraw_sampl", "sh_withdrawn", "pub settle:"] {
                assert!(!source.contains(word), "{}: {word}", path.display());
            }
        }
    }
}
