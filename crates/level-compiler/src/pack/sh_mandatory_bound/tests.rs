//! Hand-computed bound fixtures and the Build Summary text.

use std::time::Duration;

use log::Level;
use postretro_level_format::SectionId;
use postretro_level_format::cell_residency_set::{
    CellResidencySetSection, DEFAULT_LEAD, ResidencyEntry,
};
use postretro_level_format::cells::{
    CELL_FLAG_DRAWABLE, CELL_FLAG_EXTERIOR, CELL_FLAG_SOLID, CellRecord, CellsSection,
};
use postretro_level_format::cluster_directory::{
    CLUSTER_HINT_FLAG_PINNED, ClusterDirectorySection, ClusterHintRecord, ClusterRecord,
    ClusterResourceDomain, ClusterResourceRecord, ShMandatoryBoundEntry, ShMandatoryBoundFamily,
    WHOLE_MAP_WORST_CELL,
};
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::sh_pool_cost::ShDenseSlotTextures;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_test_log_capture::LogCapture;

use super::*;

const FAR: u32 = DEFAULT_LEAD * 2;
/// Resource row of the one sparse family in [`two_room_directory`].
const FAMILY: u32 = 1;

fn cells(flags: &[u32]) -> CellsSection {
    CellsSection {
        cells: flags
            .iter()
            .map(|&flags| CellRecord {
                bounds_min: [0.0; 3],
                bounds_max: [2.0, 4.0, 6.0],
                flags,
                face_start: 0,
                face_count: 0,
                portal_ref_start: 0,
                portal_ref_count: 0,
            })
            .collect(),
        portal_refs: Vec::new(),
    }
}

fn open_cells(count: usize) -> CellsSection {
    cells(&vec![CELL_FLAG_DRAWABLE; count])
}

/// One cluster per cell, with a dense id-34 row and one sparse family.
fn directory(cluster_count: u32, pinned: &[u32]) -> ClusterDirectorySection {
    ClusterDirectorySection {
        runtime_cell_count: cluster_count,
        primitive_limit: 64,
        cell_limit: 32,
        clusters: (0..cluster_count)
            .map(|cluster| ClusterRecord {
                bounds_min: [0.0; 3],
                bounds_max: [1.0; 3],
                member_start: cluster,
                member_count: 1,
                range_start: 0,
                range_count: 0,
                primitive_count: 0,
                flags: 0,
            })
            .collect(),
        resources: vec![
            ClusterResourceRecord {
                section_id: SectionId::OctahedralShVolume as u32,
                domain: ClusterResourceDomain::DenseProbe,
                dimensions: [4, 4, 4],
            },
            ClusterResourceRecord {
                section_id: SectionId::DeltaShVolumes as u32,
                domain: ClusterResourceDomain::AffinityCell,
                dimensions: [1, 1, 1],
            },
        ],
        members: (0..cluster_count).collect(),
        ranges: Vec::new(),
        seam_portal_ids: Vec::new(),
        cluster_hints: pinned
            .iter()
            .map(|&cluster_id| ClusterHintRecord {
                cluster_id,
                flags: CLUSTER_HINT_FLAG_PINNED,
                priority: 0,
            })
            .collect(),
        mandatory_bound: Vec::new(),
    }
}

fn lists(clusters: &[&[u32]]) -> ClusterLists {
    let mut lists = ClusterLists::default();
    for cluster in clusters {
        lists.push(cluster.iter().copied());
    }
    lists
}

/// Four clusters over nodes of 10, 20, 40 and 80 slots and rows of (1, 3),
/// (2, 5) and (4, 7):
///
/// | cluster | nodes | rows |
/// |---|---|---|
/// | 0 | 0, 1 | 0 |
/// | 1 | 1, 2 | 0, 1 |
/// | 2 | 3 | |
/// | 3 | 0 | 2 |
fn four_cluster_demand() -> ClusterStorageDemand {
    ClusterStorageDemand {
        cluster_nodes: lists(&[&[0, 1], &[1, 2], &[3], &[0]]),
        node_slots: vec![10, 20, 40, 80],
        families: vec![SparseFamilyDemand {
            resource_index: FAMILY,
            cluster_rows: lists(&[&[0], &[0, 1], &[], &[2]]),
            row_units: vec![(1, 3), (2, 5), (4, 7)],
        }],
    }
}

fn residency(max_lead: u32, camera_entries: &[&[(u32, u32)]]) -> CellResidencySetSection {
    let mut offsets = vec![0];
    let mut entries = Vec::new();
    for camera in camera_entries {
        entries.extend(
            camera
                .iter()
                .map(|&(cell_id, lead)| ResidencyEntry { lead, cell_id }),
        );
        offsets.push(entries.len() as u32);
    }
    CellResidencySetSection {
        max_lead,
        offsets,
        entries,
    }
}

fn family(worst_entries: u32, worst_tile_f16: u32) -> Vec<ShMandatoryBoundFamily> {
    vec![ShMandatoryBoundFamily {
        resource_index: FAMILY,
        worst_entries,
        worst_tile_f16,
    }]
}

#[test]
fn bound_matches_hand_computed_worst_cell_at_each_lead() {
    // Cluster 3 is pinned: node 0 (10 slots) and row 2 (4, 7) in every set.
    let directory = directory(4, &[3]);
    let residency = residency(
        FAR,
        &[
            // Default lead: clusters 0, 1 and the pin, so nodes 0, 1, 2 with
            // node 1 shared by two clusters and node 0 by the pin:
            // 10 + 20 + 40 = 70, not the 100 a per-cluster sum gives. Rows
            // 0, 1, 2: (1 + 2 + 4, 3 + 5 + 7), row 0 shared.
            // Maximum: adds cluster 2's node 3: 150.
            &[(0, 0), (1, DEFAULT_LEAD), (2, FAR)],
            // Default lead: cluster 2 and the pin: 80 + 10 = 90, the dense
            // worst, and rows (4, 7) only. Maximum: unchanged.
            &[(2, 0)],
            // Pins alone.
            &[],
            // Only its own cluster, which is the pin.
            &[(3, 0)],
        ],
    );

    let bound = sh_mandatory_bound(
        &directory,
        &open_cells(4),
        Some(&residency),
        &four_cluster_demand(),
    )
    .unwrap();

    assert_eq!(
        bound,
        [
            ShMandatoryBoundEntry {
                lead: DEFAULT_LEAD,
                worst_dense_slots: 90,
                worst_cell: 1,
                // The sparse worst sits in cell 0, not the dense worst cell 1.
                families: family(7, 15),
            },
            ShMandatoryBoundEntry {
                lead: FAR,
                worst_dense_slots: 150,
                worst_cell: 0,
                families: family(7, 15),
            },
        ]
    );
}

// A pin dropped from one lead's walk would shift only that entry.
#[test]
fn pins_count_at_every_stored_lead_and_only_once_when_also_reached() {
    let directory = directory(4, &[2]);
    let residency = residency(FAR, &[&[(2, 0)], &[], &[], &[]]);

    let bound = sh_mandatory_bound(
        &directory,
        &open_cells(4),
        Some(&residency),
        &four_cluster_demand(),
    )
    .unwrap();

    assert_eq!(bound.len(), 2);
    assert!(bound.iter().all(|entry| entry.worst_dense_slots == 80));
}

#[test]
fn a_maximum_within_the_default_lead_stores_one_entry() {
    let residency = residency(DEFAULT_LEAD / 2, &[&[(0, 0)], &[], &[], &[]]);

    let bound = sh_mandatory_bound(
        &directory(4, &[]),
        &open_cells(4),
        Some(&residency),
        &four_cluster_demand(),
    )
    .unwrap();

    assert_eq!(
        bound,
        [ShMandatoryBoundEntry {
            lead: DEFAULT_LEAD / 2,
            worst_dense_slots: 30,
            worst_cell: 0,
            families: family(1, 3),
        }]
    );
}

#[test]
fn a_maximum_equal_to_the_default_lead_stores_one_entry() {
    let residency = residency(DEFAULT_LEAD, &[&[], &[], &[], &[]]);

    let bound = sh_mandatory_bound(
        &directory(4, &[]),
        &open_cells(4),
        Some(&residency),
        &four_cluster_demand(),
    )
    .unwrap();

    assert_eq!(bound.len(), 1);
    assert_eq!(bound[0].lead, DEFAULT_LEAD);
}

#[test]
fn solid_and_exterior_cells_never_set_the_bound() {
    let cells = cells(&[CELL_FLAG_SOLID, CELL_FLAG_EXTERIOR, CELL_FLAG_DRAWABLE, 0]);
    let residency = residency(
        DEFAULT_LEAD,
        &[
            &[(0, 0), (1, 0), (2, 0)],
            &[(0, 0), (1, 0), (2, 0)],
            &[(3, 0)],
            &[],
        ],
    );

    let bound = sh_mandatory_bound(
        &directory(4, &[]),
        &cells,
        Some(&residency),
        &four_cluster_demand(),
    )
    .unwrap();

    assert_eq!(bound[0].worst_cell, 2);
    assert_eq!(bound[0].worst_dense_slots, 10);
}

#[test]
fn wholly_mandatory_map_reports_the_whole_map() {
    let all: &[(u32, u32)] = &[(0, 0), (1, 0), (2, 0), (3, 0)];
    let residency = residency(FAR, &[all, all, all, all]);

    let bound = sh_mandatory_bound(
        &directory(4, &[]),
        &open_cells(4),
        Some(&residency),
        &four_cluster_demand(),
    )
    .unwrap();

    // The unique union: 10 + 20 + 40 + 80, and every row once.
    for entry in &bound {
        assert_eq!(entry.worst_dense_slots, 150);
        assert_eq!(entry.families, family(7, 15));
        assert_eq!(entry.worst_cell, 0);
    }
    assert_eq!(bound.len(), 2);
}

#[test]
fn no_id51_reports_the_whole_map() {
    let bound = sh_mandatory_bound(
        &directory(4, &[]),
        &open_cells(4),
        None,
        &four_cluster_demand(),
    )
    .unwrap();

    assert_eq!(
        bound,
        [ShMandatoryBoundEntry {
            lead: 0,
            // A sum of per-cluster figures would read 180 and (8, 18).
            worst_dense_slots: 150,
            worst_cell: WHOLE_MAP_WORST_CELL,
            families: family(7, 15),
        }]
    );
}

#[test]
fn an_id51_with_no_camera_cells_reports_the_whole_map() {
    let residency = residency(FAR, &[&[], &[], &[], &[]]);
    let bound = sh_mandatory_bound(
        &directory(4, &[]),
        &cells(&[CELL_FLAG_SOLID; 4]),
        Some(&residency),
        &four_cluster_demand(),
    )
    .unwrap();

    assert_eq!(bound[0].worst_cell, WHOLE_MAP_WORST_CELL);
}

#[test]
fn no_id34_stores_no_bound() {
    let mut directory = directory(4, &[]);
    directory.resources.remove(0);

    let bound =
        sh_mandatory_bound(&directory, &open_cells(4), None, &four_cluster_demand()).unwrap();

    assert!(bound.is_empty());
}

fn indirect_only() -> ShDenseSlotTextures {
    ShDenseSlotTextures {
        indirect_format: IRRADIANCE_FORMAT_RGBA16F,
        direct_format: None,
        direct_compose: false,
        animated_direct_compose: false,
    }
}

/// `slots` at the 1,024 B of [`indirect_only`], with a sparse family priced
/// beside them: 2 entries at 8 B and 3 f16 in two 4 B words.
fn report_for(slots: u32, families: Vec<ShMandatoryBoundFamily>) -> ShMandatoryReport {
    let entries = [
        ShMandatoryBoundEntry {
            lead: DEFAULT_LEAD,
            worst_dense_slots: slots,
            worst_cell: 1,
            families,
        },
        ShMandatoryBoundEntry {
            lead: FAR,
            worst_dense_slots: slots + 1024,
            worst_cell: 0,
            families: Vec::new(),
        },
    ];
    ShMandatoryReport::price(
        &entries,
        indirect_only(),
        &open_cells(2),
        Duration::from_millis(3),
    )
    .unwrap()
}

const THRESHOLD_SLOTS: u32 = 512 * 1024;

fn logged_warnings(report: &ShMandatoryReport) -> Vec<String> {
    let capture = LogCapture::start();
    report.log();
    capture
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Warn)
        .map(|record| record.message)
        .collect()
}

#[test]
fn build_summary_reports_bound_and_warns_above_threshold() {
    let at_threshold = report_for(THRESHOLD_SLOTS, Vec::new());
    assert_eq!(
        at_threshold.lines(),
        [
            "SH mandatory memory: 512.0 MiB pool demand at 16 m lead (how far ahead of the \
             camera probes load), 524288 probe slots; dense demand peaks in cell 1, near \
             (1.0, 2.0, 3.0) engine metres",
            "  at the maximum 32 m lead: 513.0 MiB pool demand, 525312 probe slots; dense \
             demand peaks in cell 0, near (1.0, 2.0, 3.0) engine metres",
        ]
    );
    assert!(
        logged_warnings(&at_threshold).is_empty(),
        "exactly at the threshold is not above it"
    );

    // One byte over would do; a sparse entry is the smallest step: 8 B.
    let above = report_for(THRESHOLD_SLOTS, family(1, 0));
    let lines = above.lines();
    assert_eq!(lines.len(), 3);
    let warning = lines[2].strip_prefix("  warning: ").expect("warning line");
    assert!(warning.contains("above the 512.0 MiB budget"), "{warning}");
    assert!(
        warning.contains("near (1.0, 2.0, 3.0) engine metres"),
        "{warning}"
    );
    assert_eq!(logged_warnings(&above), [format!("[Compiler] {warning}")]);
}

#[test]
fn the_warning_reads_the_lead_the_pool_is_sized_from() {
    // The wider lead is over budget, the sized lead is not.
    let report = report_for(THRESHOLD_SLOTS - 1, Vec::new());

    assert!(report.lines().iter().all(|line| !line.contains("warning")));
    assert!(logged_warnings(&report).is_empty());
}

#[test]
fn sparse_families_are_priced_in_pool_units() {
    let report = report_for(0, family(2, 3));

    // 2 entries × 8 B + 2 words × 4 B, against 1,024 B per slot at the wider
    // lead.
    assert_eq!(report.leads[0].bytes, 24);
    assert_eq!(report.leads[1].bytes, 1024 * 1024);
}

#[test]
fn a_whole_map_bound_says_why_and_names_no_cell() {
    let entries = [ShMandatoryBoundEntry {
        lead: 0,
        worst_dense_slots: THRESHOLD_SLOTS + 1,
        worst_cell: WHOLE_MAP_WORST_CELL,
        families: Vec::new(),
    }];
    let report =
        ShMandatoryReport::price(&entries, indirect_only(), &open_cells(1), Duration::ZERO)
            .unwrap();

    let lines = report.lines();
    assert_eq!(
        lines[0],
        "SH mandatory memory: 512.0 MiB pool demand, 524289 probe slots, the whole map: \
         without usable portals every probe stays loaded"
    );
    assert!(lines[1].contains("usable portals"), "{}", lines[1]);
}

#[test]
fn a_level_without_a_bound_says_so() {
    assert_eq!(
        ShMandatoryReport::default().lines(),
        ["SH mandatory memory: none (this level streams no SH probes)"]
    );
}

#[test]
fn an_atlas_format_the_pool_cannot_allocate_fails_by_name() {
    let textures = ShDenseSlotTextures {
        indirect_format: u32::MAX,
        ..indirect_only()
    };
    let error = ShMandatoryReport::price(&[], textures, &open_cells(1), Duration::ZERO)
        .unwrap_err()
        .to_string();

    assert!(error.contains("atlas formats"), "{error}");
}

fn seam_window(seam: &[u32], window: &[u32]) -> SeamWindowCells {
    SeamWindowCells {
        seam_index: 0,
        seam: seam.to_vec(),
        region: seam.to_vec(),
        window: window.to_vec(),
    }
}

/// Cell 0 stores cluster 0 at the default lead and cluster 2 at the maximum;
/// cell 1 stores cluster 1; cell 2 stores cluster 2; cell 3 stores nothing.
fn window_residency() -> CellResidencySetSection {
    residency(
        FAR,
        &[&[(0, 0), (2, FAR)], &[(1, DEFAULT_LEAD)], &[(2, 0)], &[]],
    )
}

fn window_bounds(
    pinned: &[u32],
    residency: Option<&CellResidencySetSection>,
    windows: &[SeamWindowCells],
) -> Vec<Vec<ShMandatoryBoundEntry>> {
    window_demand(pinned, residency, windows)
        .into_iter()
        .map(|demand| demand.bound)
        .collect()
}

fn window_demand(
    pinned: &[u32],
    residency: Option<&CellResidencySetSection>,
    windows: &[SeamWindowCells],
) -> Vec<SeamWindowDemand> {
    seam_window_demand(
        &directory(4, pinned),
        &open_cells(4),
        residency,
        &four_cluster_demand(),
        windows,
    )
    .unwrap()
}

#[test]
fn a_window_bound_is_the_worst_cell_inside_it_and_ignores_a_worse_one_outside() {
    let residency = window_residency();
    let bounds = window_bounds(
        &[],
        Some(&residency),
        &[seam_window(&[0], &[0, 3]), seam_window(&[0], &[0, 2, 3])],
    );
    // Without cell 2's 80 slots, cell 0's 10 + 20 stand at the default lead.
    assert_eq!(
        bounds[0],
        [
            ShMandatoryBoundEntry {
                lead: DEFAULT_LEAD,
                worst_dense_slots: 30,
                worst_cell: 0,
                families: family(1, 3),
            },
            ShMandatoryBoundEntry {
                lead: FAR,
                worst_dense_slots: 110,
                worst_cell: 0,
                families: family(1, 3),
            },
        ]
    );
    assert_eq!(bounds[1][0].worst_dense_slots, 80);
    assert_eq!(bounds[1][0].worst_cell, 2);
}

#[test]
fn a_window_bound_holds_its_seams_cells_together_where_no_one_cell_needs_as_much() {
    let residency = window_residency();
    let bounds = window_bounds(
        &[],
        Some(&residency),
        &[
            seam_window(&[0, 1], &[0, 1, 3]),
            seam_window(&[0], &[0, 1, 3]),
        ],
    );
    // Cells 0 and 1 store nodes 0, 1, 2 between them: 70, node 1 once, and
    // rows 0 and 1. The worst single cell is cell 1 at 20 + 40.
    assert_eq!(bounds[0][0].worst_dense_slots, 70);
    assert_eq!(bounds[0][0].worst_cell, 1, "still the worst single cell");
    assert_eq!(bounds[0][0].families, family(3, 8));
    // The maximum lead adds cell 0's far cluster: every node.
    assert_eq!(bounds[0][1].worst_dense_slots, 150);
    // A seam of cell 0 alone needs no more than the window's worst cell.
    assert_eq!(bounds[1][0].worst_dense_slots, 60);
}

#[test]
fn a_window_bound_counts_pins_once() {
    let residency = window_residency();
    // Cluster 3 is node 0 and row 2.
    let bounds = window_bounds(
        &[3],
        Some(&residency),
        &[seam_window(&[3], &[3]), seam_window(&[0, 1], &[0, 1])],
    );
    assert_eq!(bounds[0][0].worst_dense_slots, 10);
    assert_eq!(bounds[0][0].families, family(4, 7));
    // Cell 0 stores the pin's node 0 already.
    assert_eq!(bounds[1][0].worst_dense_slots, 70);
    assert_eq!(bounds[1][0].families, family(7, 15));
}

#[test]
fn a_window_over_every_cell_of_a_one_cell_seam_bounds_what_the_level_does() {
    let residency = window_residency();
    let level = sh_mandatory_bound(
        &directory(4, &[3]),
        &open_cells(4),
        Some(&residency),
        &four_cluster_demand(),
    )
    .unwrap();
    let bounds = window_bounds(&[3], Some(&residency), &[seam_window(&[0], &[0, 1, 2, 3])]);
    assert_eq!(bounds, [level]);
}

#[test]
fn a_level_that_bounds_the_whole_map_bounds_each_window_by_it_too() {
    let windows = [seam_window(&[0], &[0]), seam_window(&[1], &[1])];
    let bounds = window_bounds(&[], None, &windows);
    assert_eq!(bounds.len(), 2);
    for bound in bounds {
        assert_eq!(bound[0].worst_dense_slots, 150);
        assert_eq!(bound[0].worst_cell, WHOLE_MAP_WORST_CELL);
    }
}

#[test]
fn a_level_with_no_probes_gives_each_window_an_empty_bound() {
    let mut directory = directory(4, &[]);
    directory.resources.clear();
    let demand = seam_window_demand(
        &directory,
        &open_cells(4),
        Some(&window_residency()),
        &four_cluster_demand(),
        &[seam_window(&[0], &[0])],
    )
    .unwrap();
    assert_eq!(demand, [SeamWindowDemand::default()]);
}

/// The settle set is what the bound was widened to hold: the seam's own cells'
/// sets at the lead a pool is sized from, and the pins.
#[test]
fn a_window_settles_its_seams_own_sets_at_the_default_lead_and_the_pins() {
    let residency = residency(
        2 * DEFAULT_LEAD,
        &[
            &[(0, 0), (1, DEFAULT_LEAD), (3, DEFAULT_LEAD + 1)],
            &[(1, 0)],
            &[(2, 0)],
            &[(3, 0)],
        ],
    );
    let settles = |pinned: &[u32], residency, seam: &[u32]| {
        let demand = window_demand(pinned, residency, &[seam_window(seam, &[0, 1, 2, 3])]);
        demand[0].settle_clusters.clone()
    };
    assert_eq!(settles(&[], Some(&residency), &[0]), [0, 1]);
    assert_eq!(settles(&[], Some(&residency), &[1, 2]), [1, 2]);
    assert_eq!(settles(&[3], Some(&residency), &[1]), [1, 3]);
    assert_eq!(settles(&[], None, &[0]), [0, 1, 2, 3], "every probe loads");
}

fn mover_record(namespace: MoverLightNamespace, carries_own_tile: bool) -> MoverDirectRecord {
    MoverDirectRecord {
        namespace,
        carries_own_tile,
        light_index: 0,
        probe_mask: 1,
    }
}

// The runtime composes direct SH for these records with neither id 41 nor id
// 45 present, and for no others.
#[test]
fn only_a_mover_record_that_owns_a_static_term_gates_static_direct_light() {
    use MoverLightNamespace::{AnimatedBaked, BakeOnlyStaticLight, StaticLight};
    for own in [StaticLight, BakeOnlyStaticLight] {
        let records = [mover_record(AnimatedBaked, true), mover_record(own, true)];
        assert!(movers_gate_static_direct(&records), "{own:?}");
    }
    assert!(!movers_gate_static_direct(&[]));
    assert!(!movers_gate_static_direct(&[
        mover_record(StaticLight, false),
        mover_record(AnimatedBaked, true),
    ]));
}

#[test]
fn a_slot_pays_for_direct_compose_when_a_mover_gates_a_level_with_only_static_direct_light() {
    let octahedral = OctahedralShVolumeSection::placeholder();
    let direct = DirectShVolumeSection::placeholder();
    let gate = [mover_record(MoverLightNamespace::StaticLight, true)];
    let composes = |direct: Option<&DirectShVolumeSection>, records: &[MoverDirectRecord]| {
        let emission = FinalizedShEmissionView::new(
            &octahedral,
            direct,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let textures = dense_slot_textures(emission, records);
        assert!(!textures.animated_direct_compose);
        textures.direct_compose
    };
    assert!(composes(Some(&direct), &gate));
    assert!(!composes(Some(&direct), &[]), "nothing to compose");
    assert!(!composes(None, &gate), "no direct light to compose");
}
