use super::*;
use crate::SectionId;
use crate::cluster_directory::ShMandatoryBoundFamily;
use crate::seams::{SeamActivation, SeamRecord};

const LEAD: u32 = 16 * 1024;

fn entry(lead: u32, worst_cell: u32, resources: &[u32]) -> ShMandatoryBoundEntry {
    ShMandatoryBoundEntry {
        lead,
        worst_dense_slots: 90,
        worst_cell,
        families: resources
            .iter()
            .map(|&resource_index| ShMandatoryBoundFamily {
                resource_index,
                worst_entries: 7,
                worst_tile_f16: 15,
            })
            .collect(),
    }
}

/// Two leads over two families, as id 49 stores them for a streamed level.
fn level_bound() -> Vec<ShMandatoryBoundEntry> {
    vec![entry(LEAD, 9, &[1, 2]), entry(2 * LEAD, 0, &[1, 2])]
}

fn record(seam_index: u32) -> SeamWindowRecord {
    SeamWindowRecord {
        seam_index,
        seam_cells: vec![3, 5],
        region_cells: vec![2, 3, 5],
        window_cells: vec![1, 2, 3, 5, 8],
        sh_bound: vec![entry(LEAD, 8, &[1, 2]), entry(2 * LEAD, 1, &[1, 2])],
        lightmap_layers: PerPool {
            lightmap: 4,
            mask: 6,
        },
    }
}

fn section() -> SeamWindowsSection {
    SeamWindowsSection {
        records: vec![record(0), record(2)],
    }
}

fn seam(name: &str, mode: SeamMode) -> SeamRecord {
    SeamRecord {
        source_entity: 1,
        name: name.to_owned(),
        target: "next".to_owned(),
        activation: SeamActivation::Touch,
        mode,
        enabled_on_spawn: true,
        brushes: Vec::new(),
        landmark_origin: [0.0; 3],
        landmark_yaw: 0.0,
        reactions: Default::default(),
    }
}

/// Seams 0 and 2 seamless, 1 classic.
fn seams() -> SeamsSection {
    SeamsSection {
        seams: vec![
            seam("door", SeamMode::Seamless),
            seam("stairs", SeamMode::Classic),
            seam("lift", SeamMode::Seamless),
        ],
    }
}

/// One more than the highest cell the fixture names.
const CELL_COUNT: usize = 9;

fn decode_error(bytes: &[u8]) -> String {
    SeamWindowsSection::from_bytes(bytes)
        .expect_err("malformed bytes must fail")
        .to_string()
}

fn level_error(section: &SeamWindowsSection) -> String {
    section
        .validate_against_level(&seams(), CELL_COUNT, &level_bound())
        .expect_err("a record the level contradicts must fail")
        .to_string()
}

fn assert_names(error: &str, parts: &[&str]) {
    for part in ["SeamWindows"].iter().chain(parts) {
        assert!(error.contains(part), "{part:?} in {error}");
    }
}

#[test]
fn a_section_round_trips() {
    let bytes = section().to_bytes().unwrap();
    assert_eq!(bytes.len(), section().byte_len().unwrap());
    assert_eq!(SeamWindowsSection::from_bytes(&bytes).unwrap(), section());
}

#[test]
fn a_record_is_laid_out_as_the_wire_contract_says() {
    let bytes = SeamWindowsSection {
        records: vec![SeamWindowRecord {
            seam_index: 7,
            seam_cells: vec![3],
            region_cells: vec![3],
            window_cells: vec![3, 4],
            sh_bound: vec![entry(LEAD, 4, &[1])],
            lightmap_layers: PerPool {
                lightmap: 11,
                mask: 12,
            },
        }],
    }
    .to_bytes()
    .unwrap();
    let mut expected = vec![1, 0];
    let words = [
        1, 7, // record count, id-61 index
        1, 3, 1, 3, 2, 3, 4, // seam, region and window cells
        1, LEAD, 90, 4, 1, 1, 7, 15, // id 49's tail
        11, 12, // lightmap and mask layers
    ];
    for word in words {
        expected.extend_from_slice(&u32::to_le_bytes(word));
    }
    assert_eq!(bytes, expected);
}

#[test]
fn a_level_that_streams_neither_family_stores_no_sh_entry_and_zero_layers() {
    let bare = SeamWindowsSection {
        records: vec![SeamWindowRecord {
            sh_bound: Vec::new(),
            lightmap_layers: PerPool {
                lightmap: 0,
                mask: 0,
            },
            ..record(0)
        }],
    };
    let read = SeamWindowsSection::from_bytes(&bare.to_bytes().unwrap()).unwrap();
    assert_eq!(read, bare);
    read.validate_against_level(&seams(), CELL_COUNT, &[])
        .unwrap();
}

#[test]
fn an_unknown_version_is_refused_by_name_at_any_length() {
    let mut bytes = section().to_bytes().unwrap();
    bytes[..2].copy_from_slice(&2u16.to_le_bytes());
    for len in [bytes.len(), 2] {
        assert_names(
            &decode_error(&bytes[..len]),
            &["version 2 is unknown", "reads version 1", "rebuild the map"],
        );
    }
}

#[test]
fn every_truncation_and_a_trailing_byte_are_refused() {
    let bytes = section().to_bytes().unwrap();
    for len in 0..bytes.len() {
        assert_names(&decode_error(&bytes[..len]), &[]);
    }
    let mut long = bytes;
    long.push(0);
    assert_names(&decode_error(&long), &["trailing bytes"]);
}

#[test]
fn a_section_of_no_records_is_refused() {
    let empty = SeamWindowsSection::default().to_bytes().unwrap();
    assert_names(&decode_error(&empty), &["holds no records"]);
}

#[test]
fn malformed_cell_lists_and_record_order_are_refused() {
    type Edit = fn(&mut SeamWindowsSection);
    let cases: [(Edit, &str); 7] = [
        (
            |section| section.records[1].seam_index = 0,
            "names seam 0 after seam 0",
        ),
        (
            |section| section.records[0].seam_cells = vec![5, 3],
            "record 0 seam cells must ascend: 3 follows 5",
        ),
        (
            |section| section.records[0].region_cells = vec![2, 3, 3, 5],
            "record 0 region cells must ascend: 3 follows 3",
        ),
        (
            |section| section.records[0].window_cells = vec![1, 2, 3, 8, 5],
            "record 0 window cells must ascend: 5 follows 8",
        ),
        (
            |section| section.records[0].region_cells = vec![2, 3],
            "record 0 seam cell 5 is outside its region",
        ),
        (
            |section| section.records[0].window_cells = vec![1, 3, 5, 8],
            "record 0 region cell 2 is outside its window",
        ),
        (
            |section| {
                section.records[1].seam_cells.clear();
                section.records[1].region_cells.clear();
                section.records[1].window_cells.clear();
            },
            "record 1 has an empty window",
        ),
    ];
    for (edit, message) in cases {
        let mut section = section();
        edit(&mut section);
        assert_names(&decode_error(&section.to_bytes().unwrap()), &[message]);
    }
}

#[test]
fn a_bound_with_too_many_leads_is_refused_by_id_49s_own_rule() {
    let mut section = section();
    section.records[0]
        .sh_bound
        .push(entry(3 * LEAD, 1, &[1, 2]));
    let bytes = section.to_bytes().unwrap();
    assert_names(
        &decode_error(&bytes),
        &["record 0 SH bound", "3 entries, at most 2"],
    );
}

#[test]
fn a_seam_whose_brushes_touch_no_cell_still_decodes() {
    let mut section = section();
    section.records[0].seam_cells.clear();
    let bytes = section.to_bytes().unwrap();
    assert_eq!(SeamWindowsSection::from_bytes(&bytes).unwrap(), section);
}

#[test]
fn a_section_that_agrees_with_its_level_passes() {
    section()
        .validate_against_level(&seams(), CELL_COUNT, &level_bound())
        .unwrap();
}

#[test]
fn a_seam_index_outside_id_61_is_refused_and_the_last_one_is_not() {
    let mut section = section();
    section.records[1].seam_index = 3;
    assert_names(
        &level_error(&section),
        &["record 1 names seam 3 of 3 in the Seams section"],
    );
}

#[test]
fn a_record_naming_a_classic_seam_is_refused() {
    let mut section = section();
    section.records[1].seam_index = 1;
    assert_names(
        &level_error(&section),
        &["record 1 names classic seam `stairs`"],
    );
}

#[test]
fn a_cell_past_the_levels_last_is_refused() {
    let error = section()
        .validate_against_level(&seams(), CELL_COUNT - 1, &level_bound())
        .expect_err("cell 8 of 8 must fail")
        .to_string();
    assert_names(&error, &["record 0 names cell 8 of 8"]);
}

#[test]
fn leads_or_families_that_differ_from_id_49s_are_refused() {
    let mut other_lead = section();
    other_lead.records[1].sh_bound[1].lead += 1;
    assert_names(
        &level_error(&other_lead),
        &["record 1 bounds leads", "ClusterDirectory"],
    );

    let mut fewer_leads = section();
    fewer_leads.records[0].sh_bound.pop();
    assert_names(&level_error(&fewer_leads), &["record 0 bounds leads"]);

    let mut other_family = section();
    other_family.records[0].sh_bound[1].families[1].resource_index = 3;
    assert_names(
        &level_error(&other_family),
        &["record 0 bounds SH families [1, 3]", "[1, 2]"],
    );
}

#[test]
fn a_worst_cell_outside_the_window_is_refused() {
    let mut section = section();
    section.records[0].sh_bound[0].worst_cell = 4;
    assert_names(
        &level_error(&section),
        &["record 0 names worst cell 4", "outside its window"],
    );
}

// A level with no usable id 51 stores one whole-map entry, and its windows
// store the same.
#[test]
fn the_whole_map_marker_stands_only_where_id_49_holds_it() {
    let whole = vec![entry(0, WHOLE_MAP_WORST_CELL, &[1, 2])];
    let mut windows = section();
    for record in &mut windows.records {
        record.sh_bound.clone_from(&whole);
    }
    windows
        .validate_against_level(&seams(), CELL_COUNT, &whole)
        .unwrap();

    let per_cell = vec![entry(0, 4, &[1, 2])];
    let error = windows
        .validate_against_level(&seams(), CELL_COUNT, &per_cell)
        .expect_err("a whole-map window beside a per-cell bound must fail")
        .to_string();
    assert_names(&error, &["outside its window"]);
}

#[test]
fn a_record_is_found_by_its_seam_and_no_other_seam_has_one() {
    let section = section();
    assert_eq!(section.record_for(2), Some(&section.records[1]));
    assert_eq!(section.record_for(1), None);
    assert_eq!(section.record_for(3), None);
}

#[test]
fn section_id_is_pinned() {
    assert_eq!(SectionId::SeamWindows as u32, 63);
    assert_eq!(SectionId::from_u32(63), Some(SectionId::SeamWindows));
}
