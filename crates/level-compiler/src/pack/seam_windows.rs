//! SeamWindows (id 63) from the planned windows and the bounds taken over them.
//! See: context/lib/build_pipeline.md §PRL section IDs (SeamWindows, id 63)

use postretro_level_format::cluster_directory::ShMandatoryBoundEntry;
use postretro_level_format::seam_windows::{SeamWindowRecord, SeamWindowsSection};
use postretro_level_format::seams::SeamsSection;

use super::lightmap_pool_bound::PoolLayers;
use crate::seam_windows::SeamWindowCells;

pub(super) struct SeamWindowsInputs<'a> {
    pub(super) windows: &'a [SeamWindowCells],
    /// Each window's SH figures, in window order.
    pub(super) sh_bounds: Vec<Vec<ShMandatoryBoundEntry>>,
    /// Each window's lightmap and mask layers, in window order.
    pub(super) lightmap_layers: Vec<PoolLayers>,
    pub(super) seams: &'a SeamsSection,
    pub(super) cell_count: usize,
    /// Id 49's bound tail.
    pub(super) level_bound: &'a [ShMandatoryBoundEntry],
}

/// `None` when no seam has a window: a map with no seamless seam packs no
/// section. Fails the build on what the loader would refuse.
pub(super) fn seam_windows_section(
    inputs: SeamWindowsInputs<'_>,
) -> anyhow::Result<Option<SeamWindowsSection>> {
    let SeamWindowsInputs {
        windows,
        sh_bounds,
        lightmap_layers,
        seams,
        cell_count,
        level_bound,
    } = inputs;
    if windows.is_empty() {
        return Ok(None);
    }
    anyhow::ensure!(
        sh_bounds.len() == windows.len() && lightmap_layers.len() == windows.len(),
        "SeamWindows: {} windows have {} SH bounds and {} lightmap bounds",
        windows.len(),
        sh_bounds.len(),
        lightmap_layers.len(),
    );
    let section = SeamWindowsSection {
        records: windows
            .iter()
            .zip(sh_bounds)
            .zip(lightmap_layers)
            .map(|((window, sh_bound), lightmap_layers)| SeamWindowRecord {
                seam_index: window.seam_index,
                seam_cells: window.seam.clone(),
                region_cells: window.region.clone(),
                window_cells: window.window.clone(),
                sh_bound,
                lightmap_layers,
            })
            .collect(),
    };
    section.validate_against_level(seams, cell_count, level_bound)?;
    Ok(Some(section))
}

#[cfg(test)]
mod tests {
    use postretro_level_format::seams::{SeamActivation, SeamMode, SeamRecord};

    use super::*;

    fn seams(modes: &[SeamMode]) -> SeamsSection {
        SeamsSection {
            seams: modes
                .iter()
                .map(|&mode| SeamRecord {
                    source_entity: 0,
                    name: "door".to_owned(),
                    target: "next".to_owned(),
                    activation: SeamActivation::Touch,
                    mode,
                    enabled_on_spawn: true,
                    brushes: Vec::new(),
                    landmark_origin: [0.0; 3],
                    landmark_yaw: 0.0,
                    reactions: Default::default(),
                })
                .collect(),
        }
    }

    fn bound(worst_dense_slots: u32, worst_cell: u32) -> Vec<ShMandatoryBoundEntry> {
        vec![ShMandatoryBoundEntry {
            lead: 16,
            worst_dense_slots,
            worst_cell,
            families: Vec::new(),
        }]
    }

    fn window(seam_index: u32, cell: u32) -> SeamWindowCells {
        SeamWindowCells {
            seam_index,
            seam: vec![cell],
            region: vec![cell],
            window: vec![cell, cell + 1],
        }
    }

    fn layers(lightmap: u32, mask: u32) -> PoolLayers {
        PoolLayers { lightmap, mask }
    }

    #[test]
    fn a_map_with_no_window_packs_no_section() {
        let section = seam_windows_section(SeamWindowsInputs {
            windows: &[],
            sh_bounds: Vec::new(),
            lightmap_layers: Vec::new(),
            seams: &seams(&[SeamMode::Classic]),
            cell_count: 4,
            level_bound: &bound(9, 0),
        })
        .unwrap();
        assert_eq!(section, None);
    }

    #[test]
    fn each_window_packs_beside_its_own_bounds() {
        let seams = seams(&[SeamMode::Seamless, SeamMode::Classic, SeamMode::Seamless]);
        let section = seam_windows_section(SeamWindowsInputs {
            windows: &[window(0, 0), window(2, 2)],
            sh_bounds: vec![bound(5, 1), bound(7, 2)],
            lightmap_layers: vec![layers(3, 1), layers(4, 2)],
            seams: &seams,
            cell_count: 4,
            level_bound: &bound(9, 0),
        })
        .unwrap()
        .expect("two windows");
        assert_eq!(
            section.records[1],
            SeamWindowRecord {
                seam_index: 2,
                seam_cells: vec![2],
                region_cells: vec![2],
                window_cells: vec![2, 3],
                sh_bound: bound(7, 2),
                lightmap_layers: layers(4, 2),
            }
        );
        assert_eq!(section.records[0].sh_bound, bound(5, 1));
        assert_eq!(section.records[0].lightmap_layers, layers(3, 1));
    }

    #[test]
    fn the_build_fails_on_a_section_the_loader_would_refuse() {
        let packed = |cell_count| {
            seam_windows_section(SeamWindowsInputs {
                windows: &[window(0, 0)],
                sh_bounds: vec![bound(5, 1)],
                lightmap_layers: vec![layers(3, 1)],
                seams: &seams(&[SeamMode::Seamless]),
                cell_count,
                level_bound: &bound(9, 0),
            })
        };
        assert!(packed(2).is_ok());
        let error = packed(1).unwrap_err().to_string();
        assert!(error.contains("SeamWindows"), "{error}");
    }
}
