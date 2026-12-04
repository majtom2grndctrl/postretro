//! Persist the `lightmap_section` entry, texel-step report and block-memo keys first, without a second section-sized buffer.
//! See: context/lib/development_guide.md §1.4 (resource lifetime).

use postretro_level_format::lightmap::LightmapSection;

use super::TexelStepReport;
use super::block_memo::BlockKeyInput;
use crate::cache::{CacheKey, StageCache};

/// Store the texel-step report, then the key inputs of the block-memo
/// entries the section's blocks were encoded under, then the section's wire
/// bytes, as one entry, so a memo hit repeats the cold build's warnings and
/// keeps its block entries, and can never lose either apart from the
/// section.
pub(super) fn cache_lightmap_section(
    cache: &StageCache,
    key: &CacheKey,
    section: &LightmapSection,
    texel_steps: &TexelStepReport,
    block_inputs: &[BlockKeyInput],
) {
    let report = texel_steps.to_bytes();
    let entry_len = report.len() + 4 + 32 * block_inputs.len() + section.byte_len();
    cache.put_streamed(key, entry_len as u64, |writer| {
        writer.write_all(&report)?;
        writer.write_all(&(block_inputs.len() as u32).to_le_bytes())?;
        for input in block_inputs {
            writer.write_all(input)?;
        }
        section.write_to(writer)
    });
}

/// Split a section entry's bytes after its report into the listed block
/// key inputs and the section's wire bytes.
pub(super) fn split_block_inputs(bytes: &[u8]) -> Option<(Vec<BlockKeyInput>, &[u8])> {
    let count = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let end = 4usize.checked_add(count.checked_mul(32)?)?;
    let listed = bytes.get(4..end)?;
    let inputs = listed.as_chunks::<32>().0.to_vec();
    Some((inputs, &bytes[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::lightmap::{
        IRRADIANCE_FORMAT_RGBA16F, LightmapBlock, LightmapMode,
    };

    #[test]
    fn streamed_lightmap_cache_matches_contiguous_entry_including_report_and_header() {
        let directory = tempfile::tempdir().unwrap();
        let cache = StageCache::new(directory.path()).unwrap();
        let section = LightmapSection {
            direction_texel_scale: 2,
            irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
            mode: LightmapMode::Shadowed,
            blocks: (0..3)
                .map(|cell_id| LightmapBlock {
                    codec: postretro_level_format::coded_plane::BlockCodec::Raw,
                    cell_id,
                    width: 16,
                    height: 16,
                    irradiance: vec![cell_id as u8 + 1; 16 * 16 * 8],
                    direction: vec![cell_id as u8 + 7; 8 * 8 * 2],
                })
                .collect(),
        };
        let streamed = CacheKey::new("lightmap_section", 1, b"streamed");
        let contiguous = CacheKey::new("lightmap_section_reference", 1, b"contiguous");
        let report = TexelStepReport::default();
        let inputs = [[3u8; 32], [9u8; 32]];
        cache_lightmap_section(&cache, &streamed, &section, &report, &inputs);
        let listed = [&2u32.to_le_bytes()[..], &inputs[0], &inputs[1]].concat();
        cache.put(
            &contiguous,
            &[report.to_bytes(), listed, section.to_bytes()].concat(),
        );
        assert_eq!(
            std::fs::read(directory.path().join(streamed.as_filename())).unwrap(),
            std::fs::read(directory.path().join(contiguous.as_filename())).unwrap(),
        );
        let access = cache.test_access("lightmap_section");
        assert_eq!(access.streamed_writes, 1);
        let bound = section.index_bytes().len().max(
            section
                .blocks
                .iter()
                .map(|block| block.irradiance.len() + block.direction.len())
                .max()
                .unwrap(),
        );
        assert!(access.max_streamed_write_bytes <= bound);
        assert!(bound < section.byte_len());
    }
}
