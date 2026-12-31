//! SeamWindows (id 63) at load: exposure, and each refusal by name.

use postretro_level_format::cluster_directory::ShMandatoryBoundEntry;
use postretro_level_format::environment_volumes::{EnvironmentBrush, EnvironmentPlane};
use postretro_level_format::lightmap_pool::PerPool;
use postretro_level_format::seam_windows::{SeamWindowRecord, SeamWindowsSection};
use postretro_level_format::seams::{SeamActivation, SeamMode, SeamRecord, SeamsSection};
use postretro_level_format::{SectionBlob, SectionId};

use super::tests::{cluster_directory_blob, zero_grid_cluster_directory};
use crate::prl_load_test_fixtures::write_prl_load_fixture;
use crate::{LevelWorld, load_prl};

const LEAD: u32 = 16 * 1024;

fn bound(worst_cell: u32) -> Vec<ShMandatoryBoundEntry> {
    vec![ShMandatoryBoundEntry {
        lead: LEAD,
        worst_dense_slots: 64,
        worst_cell,
        families: Vec::new(),
    }]
}

fn seams(mode: SeamMode) -> SeamsSection {
    SeamsSection {
        seams: vec![SeamRecord {
            source_entity: 3,
            name: "door".to_owned(),
            target: "next".to_owned(),
            activation: SeamActivation::Touch,
            mode,
            enabled_on_spawn: true,
            brushes: vec![EnvironmentBrush {
                aabb_min: [0.0; 3],
                aabb_max: [1.0; 3],
                planes: vec![
                    EnvironmentPlane {
                        normal: [1.0, 0.0, 0.0],
                        distance: 1.0
                    };
                    4
                ],
            }],
            landmark_origin: [0.0; 3],
            landmark_yaw: 0.0,
            reactions: Default::default(),
        }],
    }
}

/// The fixture level's one seam, over both of its cells.
fn windows() -> SeamWindowsSection {
    SeamWindowsSection {
        records: vec![SeamWindowRecord {
            seam_index: 0,
            seam_cells: vec![0],
            region_cells: vec![0],
            window_cells: vec![0, 1],
            sh_bound: bound(1),
            lightmap_layers: PerPool {
                lightmap: 3,
                mask: 2,
            },
        }],
    }
}

/// The two-cell fixture level's sections: a seam, a bounded id 49 and
/// `windows`' bytes.
fn sections(mode: SeamMode, windows: Vec<u8>) -> Vec<SectionBlob> {
    let mut directory = zero_grid_cluster_directory(&[SectionId::OctahedralShVolume]);
    directory.mandatory_bound = bound(0);
    vec![
        SectionBlob {
            section_id: SectionId::Seams as u32,
            version: 1,
            data: seams(mode).to_bytes(),
        },
        cluster_directory_blob(&directory),
        SectionBlob {
            section_id: SectionId::SeamWindows as u32,
            version: 1,
            data: windows,
        },
    ]
}

/// A level whose one seamless seam has a window.
pub(super) fn windowed_level_sections() -> Vec<SectionBlob> {
    sections(SeamMode::Seamless, windows().to_bytes().unwrap())
}

fn load(blobs: Vec<SectionBlob>, name: &str) -> Result<LevelWorld, String> {
    let path = write_prl_load_fixture(blobs, name);
    let result = load_prl(path.to_str().unwrap());
    std::fs::remove_file(path).unwrap();
    result.map_err(|error| error.to_string())
}

fn refusal(mode: SeamMode, windows: Vec<u8>, name: &str) -> String {
    let error = load(sections(mode, windows), name).err().unwrap();
    assert!(error.contains("SeamWindows"), "{error}");
    error
}

#[test]
fn seam_windows_load_beside_the_seams_they_name() {
    let world = load(
        windowed_level_sections(),
        "postretro_seam_windows_present.prl",
    )
    .unwrap();
    assert_eq!(world.seam_windows, Some(windows()));
}

#[test]
fn a_level_without_the_section_says_so_rather_than_holding_no_records() {
    let mut blobs = windowed_level_sections();
    blobs.pop();
    let world = load(blobs, "postretro_seam_windows_absent.prl").unwrap();
    assert_eq!(world.seams.seams.len(), 1);
    assert_eq!(world.seam_windows, None);
}

#[test]
fn an_unknown_seam_windows_version_is_refused_by_name() {
    let mut bytes = windows().to_bytes().unwrap();
    bytes[..2].copy_from_slice(&9u16.to_le_bytes());
    let error = refusal(
        SeamMode::Seamless,
        bytes,
        "postretro_seam_windows_version.prl",
    );
    assert!(error.contains("version 9 is unknown"), "{error}");
    assert!(error.contains("rebuild the map"), "{error}");
}

#[test]
fn an_index_or_cell_outside_the_level_is_refused_by_name() {
    let refused = |edit: fn(&mut SeamWindowRecord), name: &str| {
        let mut windows = windows();
        edit(&mut windows.records[0]);
        refusal(SeamMode::Seamless, windows.to_bytes().unwrap(), name)
    };
    let error = refused(
        |record| record.seam_index = 1,
        "postretro_seam_windows_index.prl",
    );
    assert!(error.contains("names seam 1 of 1"), "{error}");
    // The level has two cells: cell 1 loads above, cell 2 is the first past.
    let error = refused(
        |record| record.window_cells = vec![0, 1, 2],
        "postretro_seam_windows_cell.prl",
    );
    assert!(error.contains("names cell 2 of 2"), "{error}");
}

#[test]
fn a_window_for_a_classic_seam_is_refused_by_name() {
    let error = refusal(
        SeamMode::Classic,
        windows().to_bytes().unwrap(),
        "postretro_seam_windows_classic.prl",
    );
    assert!(error.contains("names classic seam `door`"), "{error}");
}

#[test]
fn a_bound_at_other_leads_than_the_directorys_is_refused_by_name() {
    let mut windows = windows();
    windows.records[0].sh_bound[0].lead += 1;
    let error = refusal(
        SeamMode::Seamless,
        windows.to_bytes().unwrap(),
        "postretro_seam_windows_leads.prl",
    );
    assert!(error.contains("ClusterDirectory"), "{error}");
}
