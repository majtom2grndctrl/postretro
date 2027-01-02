//! The row rule and its frame count on hand-built directories. What the
//! renderer composes for the same directory is its own test.

use super::*;
use crate::cluster_directory::{
    ClusterRangeRecord, ClusterRecord, ClusterResourceDomain, ClusterResourceRecord,
};

const BASE: u32 = 0;
const INDIRECT_DELTA: u32 = 1;
const DIRECT_DELTA: u32 = 2;

/// Clusters of `(resource, start, count)` ranges over `grid`.
fn directory(grid: [u32; 3], clusters: &[&[(u32, u32, u32)]]) -> ClusterDirectorySection {
    let resource = |section: SectionId, domain, dimensions| ClusterResourceRecord {
        section_id: section as u32,
        domain,
        dimensions,
    };
    let rows = grid.map(|dimension| dimension.div_ceil(4));
    let mut section = ClusterDirectorySection {
        runtime_cell_count: 0,
        primitive_limit: 0,
        cell_limit: 0,
        clusters: Vec::new(),
        resources: vec![
            resource(
                SectionId::OctahedralShVolume,
                ClusterResourceDomain::DenseProbe,
                grid,
            ),
            resource(
                SectionId::DeltaShVolumes,
                ClusterResourceDomain::AffinityCell,
                rows,
            ),
            resource(
                SectionId::DirectShDeltaVolumes,
                ClusterResourceDomain::AffinityCell,
                rows,
            ),
        ],
        members: Vec::new(),
        ranges: Vec::new(),
        seam_portal_ids: Vec::new(),
        cluster_hints: Vec::new(),
        mandatory_bound: Vec::new(),
    };
    for ranges in clusters {
        section.clusters.push(ClusterRecord {
            bounds_min: [0.0; 3],
            bounds_max: [1.0; 3],
            member_start: 0,
            member_count: 0,
            range_start: section.ranges.len() as u32,
            range_count: ranges.len() as u32,
            primitive_count: 0,
            flags: 0,
        });
        let ranges = ranges
            .iter()
            .map(|&(resource_index, start, count)| ClusterRangeRecord {
                resource_index,
                start,
                count,
            });
        section.ranges.extend(ranges);
    }
    section
}

fn probes(count: u32) -> Vec<OctahedralShProbe> {
    let probe = OctahedralShProbe {
        validity: 1,
        ..OctahedralShProbe::default()
    };
    vec![probe; count as usize]
}

const EVERY_PASS: ShDirectPasses = ShDirectPasses {
    direct: true,
    animated: true,
};

fn work(
    directory: &ClusterDirectorySection,
    probes: &[OctahedralShProbe],
    passes: ShDirectPasses,
    clusters: &[u32],
) -> HeldComposeWork {
    let level = HeldShLevel {
        directory,
        grid_dimensions: directory.resources[0].dimensions,
        probes,
        direct_base: passes.direct,
        passes,
    };
    level.compose_work(clusters).unwrap()
}

/// Rows of one brick each in a line, all in one cluster.
fn line(rows: u32) -> (ClusterDirectorySection, Vec<OctahedralShProbe>) {
    let grid = [4 * rows, 1, 1];
    (directory(grid, &[&[(BASE, 0, 4 * rows)]]), probes(4 * rows))
}

/// Three passes a row leave one of a frame's hundred unspent: a row never
/// splits across frames.
#[test]
fn a_frame_takes_whole_rows_up_to_the_cap() {
    let whole = HELD_ROW_PASSES_BESIDE as u32 / 3;
    for (rows, frames) in [(1, 1), (whole, 1), (whole + 1, 2), (10 * whole, 10)] {
        let (directory, probes) = line(rows);
        let expected = HeldComposeWork {
            rows: rows as usize,
            row_passes: 3 * rows as usize,
            frames,
        };
        assert_eq!(work(&directory, &probes, EVERY_PASS, &[0]), expected);
    }
}

#[test]
fn a_frame_with_any_room_takes_one_group_whatever_it_costs() {
    let mut room = RowPassRoom::new(4);
    assert!(room.take(9));
    assert!(room.is_spent());
    assert!(!room.take(1));

    let mut begun = RowPassRoom::new(4);
    assert!(begun.take(1));
    assert!(!begun.take(9), "it is not the first");
    assert!(!RowPassRoom::new(0).take(1));
}

#[test]
fn a_row_costs_the_passes_its_level_runs_and_it_is_resident_in() {
    // Cluster 1 holds only sparse rows: row 1 bounced, row 2 direct.
    let directory = directory(
        [12, 1, 1],
        &[
            &[(BASE, 0, 4)],
            &[(INDIRECT_DELTA, 1, 1), (DIRECT_DELTA, 2, 1)],
        ],
    );
    let probes = probes(12);
    let passes_of = |passes, clusters: &[u32]| {
        let work = work(&directory, &probes, passes, clusters);
        (work.rows, work.row_passes)
    };
    let none = ShDirectPasses::default();
    let fixed = ShDirectPasses {
        direct: true,
        animated: false,
    };
    assert_eq!(passes_of(none, &[0]), (1, 1));
    assert_eq!(passes_of(none, &[1]), (1, 1), "a direct row never composes");
    assert_eq!(passes_of(fixed, &[0]), (1, 2));
    assert_eq!(passes_of(fixed, &[1]), (2, 2));
    assert_eq!(passes_of(EVERY_PASS, &[1]), (2, 3));
}

#[test]
fn a_row_two_clusters_share_counts_once_and_one_with_no_stored_probe_not_at_all() {
    let shared = directory([12, 1, 1], &[&[(BASE, 0, 6)], &[(BASE, 6, 6)]]);
    let mut probes = probes(12);
    assert_eq!(work(&shared, &probes, EVERY_PASS, &[0, 1]).rows, 3);
    for probe in &mut probes[8..] {
        probe.validity = 0;
    }
    assert_eq!(work(&shared, &probes, EVERY_PASS, &[0, 1]).rows, 2);
    assert_eq!(
        work(&shared, &probes, EVERY_PASS, &[]),
        HeldComposeWork::default()
    );
}

#[test]
fn a_range_outside_the_grid_or_a_cluster_outside_the_directory_is_an_error() {
    let level = |directory| HeldShLevel {
        directory,
        grid_dimensions: [4, 1, 1],
        probes: &[],
        direct_base: false,
        passes: ShDirectPasses::default(),
    };
    let wide = directory([4, 1, 1], &[&[(INDIRECT_DELTA, 0, 2)]]);
    assert_eq!(
        level(&wide).compose_work(&[0]),
        Err(AffinityRowError::OutsideGrid)
    );
    assert_eq!(
        level(&wide).compose_work(&[1]),
        Err(AffinityRowError::MalformedDirectory)
    );
}

#[test]
fn a_run_of_probes_names_the_rows_it_crosses() {
    // Seven probes across is two rows, the second three probes wide.
    let grid = [7, 5, 1];
    let rows = |start, len| run_rows(grid, start, len).collect::<Vec<_>>();
    assert_eq!(rows(2, 1), [0]);
    assert_eq!(rows(2, 5), [0, 1]);
    assert_eq!(rows(5, 4), [1, 0], "onto the next line");
    assert_eq!(rows(28, 7), [2, 3]);
    for row in 0..4 {
        let crossed: Vec<u32> = (0..35).filter(|&dense| rows(dense, 1) == [row]).collect();
        assert_eq!(row_probes(grid, row).collect::<Vec<_>>(), crossed);
    }
}
