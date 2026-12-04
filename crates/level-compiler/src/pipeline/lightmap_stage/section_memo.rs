// The composited lightmap section memo: its key, the validated hit, and the entries it spares.
// See: context/lib/build_pipeline.md §Build Cache (Lightmap — composited section)

use postretro_level_format::coded_plane::CodecIdentity;
use postretro_level_format::lightmap::LightmapSection;

use super::block_memo::BlockKeyInput;
use super::cache::split_block_inputs;
use super::layer_items::layer_hashes;
use crate::cache::{CacheKey, StageCache};
use crate::lightmap_bake::{LightmapConfig, PreparedAtlas};
use crate::lightmap_layer::{self, SharedAtlas};
use crate::texel_step_detector::{CutSites, TexelStepReport};

/// A validated section hit: the section, its texel-step report, and the
/// key inputs of the block-memo entries its blocks were encoded under.
pub(super) struct SectionHit {
    pub(super) section: LightmapSection,
    pub(super) report: TexelStepReport,
    pub(super) block_inputs: Vec<BlockKeyInput>,
}

/// The section memo's key (with a cache) and its validated hit, if any.
pub(super) struct SectionMemo {
    pub(super) key: Option<CacheKey>,
    pub(super) cached: Option<SectionHit>,
}

/// Key the section memo, read and validate it unless a bypass applies, and
/// log the outcome.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_section_memo(
    stage_cache: Option<&StageCache>,
    layer_prefixes: &[blake3::Hasher],
    prepared: &PreparedAtlas,
    shared: &SharedAtlas<'_>,
    config: &LightmapConfig,
    step_threshold: f32,
    layer_light_count: usize,
    bypass_reads: bool,
    bypass_section_memos: bool,
) -> SectionMemo {
    let section_key = stage_cache.map(|_| {
        let input_hash = lightmap_layer::section_input_hash(
            layer_hashes(layer_prefixes, prepared.layer_count),
            shared,
            config.lightmap_density,
            config.uncompressed_irradiance,
            config.direction_texel_scale,
            step_threshold,
            &prepared.cut_parents,
            crate::ray_traversal::TRACER_EPOCH,
            CodecIdentity::current(config.section_codec),
        );
        CacheKey::new(
            "lightmap_section",
            lightmap_layer::LIGHTMAP_SECTION_VERSION,
            &input_hash,
        )
    });
    let cached_section = stage_cache
        .filter(|_| !bypass_reads && !bypass_section_memos)
        .zip(section_key.as_ref())
        .and_then(|(cache, key)| cache.get(key))
        .and_then(|bytes| {
            let sites = CutSites::new(&prepared.cut_parents, &prepared.charts);
            let Some((report, rest)) = TexelStepReport::parse(&bytes, layer_light_count, &sites)
            else {
                log::warn!(
                    "[Compiler] corrupt lightmap section, recomposing: malformed texel-step report"
                );
                return None;
            };
            let Some((block_inputs, section_bytes)) = split_block_inputs(rest) else {
                log::warn!(
                    "[Compiler] corrupt lightmap section, recomposing: malformed block-memo list"
                );
                return None;
            };
            match postretro_level_format::lightmap::LightmapSection::from_bytes(section_bytes) {
                Ok(section) => match lightmap_layer::validate_cached_lightmap_section(
                    &section,
                    shared,
                    config.uncompressed_irradiance,
                ) {
                    Ok(()) => Some(SectionHit {
                        section,
                        report,
                        block_inputs,
                    }),
                    Err(reason) => {
                        log::warn!(
                            "[Compiler] lightmap_section cache entry does not match current atlas ({reason}), recomposing"
                        );
                        None
                    }
                },
                Err(err) => {
                    log::warn!("[Compiler] corrupt lightmap section, recomposing: {err}");
                    None
                }
            }
        });
    let compose_lightmap = cached_section.is_none();
    if stage_cache.is_some() {
        let outcome = if bypass_reads {
            "bypassed (reach verify)"
        } else if bypass_section_memos {
            "bypassed (chart dump)"
        } else if compose_lightmap {
            "miss"
        } else {
            "hit"
        };
        // On a hit the memo stands in for every partition, layer memo and
        // block memo it summarizes; the stage marks them, and its settle
        // keeps each light's directory, for the next edit's recompose.
        log::info!("[cache] lightmap_section {outcome}");
    }
    SectionMemo {
        key: section_key,
        cached: cached_section,
    }
}
