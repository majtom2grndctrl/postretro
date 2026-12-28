//! Optional seam-window section: absent means no seamless seam has a window;
//! malformed bytes, or bytes the rest of the level contradicts, fail the load.
//! See: context/lib/build_pipeline.md §PRL section IDs (SeamWindows, id 63)

use postretro_level_format::cluster_directory::ShMandatoryBoundEntry;
use postretro_level_format::seam_windows::SeamWindowsSection;
use postretro_level_format::seams::SeamsSection;

use crate::prl::PrlLoadError;
use crate::prl_loader::section_validation_from_error;

/// What a level's seam windows are checked against, its seams aside.
#[derive(Clone, Copy)]
pub(crate) struct SeamWindowLevel<'a> {
    pub(crate) cell_count: usize,
    /// Id 49's bound; empty on a level without the section.
    pub(crate) mandatory_bound: &'a [ShMandatoryBoundEntry],
}

/// `None` when the section is absent, so a crossing can tell a level with no
/// windows at all, which may need a rebuild, from one seam without a record.
pub(crate) fn decode_seam_windows(
    data: Option<Vec<u8>>,
    seams: &SeamsSection,
    level: SeamWindowLevel<'_>,
) -> Result<Option<SeamWindowsSection>, PrlLoadError> {
    let Some(data) = data else {
        return Ok(None);
    };
    SeamWindowsSection::from_bytes(&data)
        .and_then(|section| {
            section.validate_against_level(seams, level.cell_count, level.mandatory_bound)?;
            Ok(Some(section))
        })
        .map_err(|error| section_validation_from_error("SeamWindows", error))
}
