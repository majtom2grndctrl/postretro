// Proofs for lightmap streaming I/O: mode selection, index-only load, counted pair and span reads.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §4

use std::path::PathBuf;
use std::sync::Arc;

use log::Level;
use postretro_level_format::cell_residency_set::{CellResidencySetSection, ResidencyEntry};
use postretro_level_format::lightmap::{
    DIRECTION_TEXEL_BYTES, IRRADIANCE_FORMAT_RGBA16F, IRRADIANCE_TEXEL_BYTES, LightmapBlock,
    LightmapBlockPayload, LightmapMode, LightmapSection,
};
use postretro_level_format::lightmap_pool_bound::LightmapPoolBoundSection;
use postretro_level_format::shadowmask_atlas::{
    ShadowmaskAtlasSection, ShadowmaskOwnerBounds, group_plane_len,
};
use postretro_level_format::{SectionBlob, SectionId};
use postretro_test_log_capture::LogCapture;

use super::storage::{LightmapResidencyReason, select_lightmap_residency};
use super::*;
use crate::LevelWorld;
use crate::prl_container::PrlContainer;
use crate::prl_load_test_fixtures::{write_portal_prl_load_fixture, write_prl_load_fixture};
use crate::prl_streaming::{lightmap_mode_for_table, load_prl_with_modes_for_test};
use crate::sh_stream::{ShStorage, ShStreamingMode, read_container_positionally};

const LIGHTMAP: u32 = SectionId::Lightmap as u32;
const SHADOWMASK: u32 = SectionId::ShadowmaskAtlas as u32;
/// Cells in both the portal and the portal-free load fixtures.
const FIXTURE_CELLS: usize = 2;
/// Both load fixtures carry no faces and no lights.
const FACE_FREE_BOUNDS: ShadowmaskOwnerBounds = ShadowmaskOwnerBounds {
    face_count: 0,
    static_spec_light_count: 0,
};

/// What every fixture with blocks and id 51 stores for id 58.
const FIXTURE_POOL_BOUND: LightmapPoolBoundSection = LightmapPoolBoundSection {
    worst_lightmap_layers: 27,
    worst_mask_layers: 12,
};

#[path = "plane_presence_tests.rs"]
mod plane_presence_tests;

// ---- Fixtures ----

/// Blocks at these extents, one per cell, with distinct bytes per block.
fn lightmap_section(extents: &[(u16, u16)]) -> LightmapSection {
    LightmapSection {
        direction_texel_scale: 2,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        mode: LightmapMode::Shadowed,
        blocks: extents
            .iter()
            .enumerate()
            .map(|(cell, &(width, height))| {
                let texels = usize::from(width) * usize::from(height);
                LightmapBlock {
                    codec: postretro_level_format::coded_plane::BlockCodec::Raw,
                    cell_id: cell as u32,
                    width,
                    height,
                    irradiance: vec![cell as u8 + 1; texels * IRRADIANCE_TEXEL_BYTES],
                    direction: vec![200 - cell as u8; texels / 4 * DIRECTION_TEXEL_BYTES],
                }
            })
            .collect(),
    }
}

/// Groups at these extents, with an empty owner table for the fixtures'
/// face-free Geometry.
fn shadowmask_section(extents: &[(u16, u16)]) -> ShadowmaskAtlasSection {
    ShadowmaskAtlasSection::whole_block(
        Vec::new(),
        extents
            .iter()
            .enumerate()
            .map(|(block, &(width, height))| {
                let len = group_plane_len(u32::from(width), u32::from(height)).unwrap() as usize;
                [vec![block as u8 + 10; len], vec![block as u8 + 110; len]]
            })
            .collect(),
        extents.iter().copied(),
    )
}

/// Every cell mandatory from every camera cell of the two-cell fixtures.
fn residency_set() -> CellResidencySetSection {
    let entry = |cell_id| ResidencyEntry { lead: 0, cell_id };
    CellResidencySetSection {
        max_lead: 32 * 1024,
        offsets: vec![0, 2, 4],
        entries: vec![entry(0), entry(1), entry(0), entry(1)],
    }
}

fn blob(section_id: SectionId, data: Vec<u8>) -> SectionBlob {
    SectionBlob {
        section_id: section_id as u32,
        version: 1,
        data,
    }
}

/// Id 51, then id 22 immediately followed by id 42, so a coalesced span can
/// join the tail of one to the head of the other.
fn lighting_blobs(
    lightmap: &LightmapSection,
    shadowmask: Option<&ShadowmaskAtlasSection>,
    with_residency_set: bool,
) -> Vec<SectionBlob> {
    let mut blobs = Vec::new();
    if with_residency_set {
        blobs.push(blob(
            SectionId::CellResidencySet,
            residency_set().to_bytes(postretro_level_format::coded_plane::BlockCodec::Zstd),
        ));
        if !lightmap.blocks.is_empty() {
            blobs.push(blob(
                SectionId::LightmapPoolBound,
                FIXTURE_POOL_BOUND.to_bytes(),
            ));
        }
    }
    blobs.push(blob(SectionId::Lightmap, lightmap.to_bytes()));
    if let Some(shadowmask) = shadowmask {
        blobs.push(blob(SectionId::ShadowmaskAtlas, shadowmask.to_bytes()));
    }
    blobs
}

/// A temp PRL removed on drop. The name keeps parallel tests apart.
struct Fixture(PathBuf);

impl Fixture {
    fn with_portals(name: &str, blobs: Vec<SectionBlob>) -> Self {
        Self(write_portal_prl_load_fixture(blobs, name))
    }

    fn without_portals(name: &str, blobs: Vec<SectionBlob>) -> Self {
        Self(write_prl_load_fixture(blobs, name))
    }

    fn load(&self, lightmap: LightmapStreamingMode) -> LevelWorld {
        load_prl_with_modes_for_test(self.0.to_str().unwrap(), ShStreamingMode::Off, lightmap)
            .unwrap_or_else(|error| panic!("{}: load failed: {error}", self.0.display()))
    }

    /// Ids 22/42 through the production load reads and storage, bypassing
    /// the rest of the loader.
    fn manifest(&self) -> Arc<LightmapStreamManifest> {
        let (file, meta) = read_container_positionally(self.0.to_str().unwrap()).unwrap();
        let container = PrlContainer::from_positional(file, meta, false);
        let (lightmap, mut read) =
            read_lightmap_for_residency(&container, stream_inputs(), FIXTURE_CELLS).unwrap();
        let lightmap = lightmap.expect("fixture carries id 22").index;
        let shadowmask = read
            .read_shadowmask(&container, Some(&lightmap), FACE_FREE_BOUNDS)
            .unwrap()
            .map(|loaded| loaded.index);
        match read
            .into_storage(&container, Some(&lightmap), shadowmask.as_ref(), None)
            .unwrap()
        {
            LightmapStorage::Streaming(manifest) => manifest,
            LightmapStorage::AllResident => panic!("fixture must stream"),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        std::fs::remove_file(&self.0).ok();
    }
}

fn stream_inputs() -> LightmapResidencyInputs {
    LightmapResidencyInputs {
        requested: LightmapStreamingMode::Stream,
        has_residency_set: true,
        has_usable_portals: true,
        has_retained_file: true,
    }
}

fn expected_payload(
    lightmap: &LightmapSection,
    shadowmask: Option<&ShadowmaskAtlasSection>,
    block: usize,
) -> LightmapBlockPayload {
    LightmapBlockPayload {
        irradiance: lightmap.blocks[block].irradiance.clone(),
        direction: lightmap.blocks[block].direction.clone(),
        shadowmask: shadowmask.map(|section| section.blocks[block].clone()),
    }
}

fn range_len(range: &std::ops::Range<u64>) -> u64 {
    range.end - range.start
}

// ---- Mode selection ----

#[test]
fn residency_streams_only_with_request_residency_set_portals_file_and_blocks() {
    assert_eq!(
        select_lightmap_residency(stream_inputs(), 3),
        (
            LightmapStreamingMode::Stream,
            LightmapResidencyReason::Streamed
        )
    );
    let blocked = [
        (
            LightmapResidencyInputs {
                requested: LightmapStreamingMode::AllResident,
                ..stream_inputs()
            },
            LightmapResidencyReason::RequestedAllResident,
        ),
        (
            LightmapResidencyInputs {
                has_usable_portals: false,
                ..stream_inputs()
            },
            LightmapResidencyReason::NoUsablePortals,
        ),
        (
            LightmapResidencyInputs {
                has_residency_set: false,
                ..stream_inputs()
            },
            LightmapResidencyReason::NoResidencySet,
        ),
        (
            LightmapResidencyInputs {
                has_retained_file: false,
                ..stream_inputs()
            },
            LightmapResidencyReason::NoRetainedFile,
        ),
    ];
    for (inputs, reason) in blocked {
        assert_eq!(
            select_lightmap_residency(inputs, 3),
            (LightmapStreamingMode::AllResident, reason)
        );
    }
    assert_eq!(
        select_lightmap_residency(stream_inputs(), 0),
        (
            LightmapStreamingMode::AllResident,
            LightmapResidencyReason::NoLightmapBlocks
        ),
        "a zero-block level stays in placeholder mode"
    );
    assert_eq!(
        select_lightmap_residency(
            LightmapResidencyInputs {
                has_retained_file: false,
                ..stream_inputs()
            },
            0
        ),
        (
            LightmapStreamingMode::AllResident,
            LightmapResidencyReason::NoLightmapBlocks
        ),
        "without id 22 the load keeps no file; the missing blocks are the reason"
    );
}

#[test]
fn a_level_without_id22_logs_no_lightmap_blocks_as_its_residency_reason() {
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_no_id22_reason.prl",
        vec![blob(
            SectionId::CellResidencySet,
            residency_set().to_bytes(postretro_level_format::coded_plane::BlockCodec::Zstd),
        )],
    );
    let capture = LogCapture::start();
    let world = fixture.load(LightmapStreamingMode::Stream);
    assert_eq!(
        world.lightmap_storage().mode(),
        LightmapStreamingMode::AllResident
    );
    capture.assert_logged_once(
        Level::Info,
        "Lightmap residency: all-resident, 0 cell block(s) (level has no lightmap cell blocks",
    );
    capture.assert_not_logged(Level::Info, "retained file");
}

#[test]
fn level_without_portals_loads_all_resident_when_streaming_is_requested() {
    let lightmap = lightmap_section(&[(8, 4), (4, 4)]);
    let fixture = Fixture::without_portals(
        "postretro_test_lm_stream_no_portals.prl",
        lighting_blobs(&lightmap, None, true),
    );
    let world = fixture.load(LightmapStreamingMode::Stream);
    assert!(!world.has_portals);
    assert!(world.cell_residency_set.is_some());
    assert!(!world.lightmap_storage().is_streaming());
    assert_eq!(world.gpu_lighting_payloads.blocks.len(), 2);
    assert_eq!(
        world.gpu_lighting_payloads.blocks[0],
        expected_payload(&lightmap, None, 0)
    );
}

#[test]
fn level_without_a_residency_set_loads_all_resident_when_streaming_is_requested() {
    let lightmap = lightmap_section(&[(8, 4), (4, 4)]);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_no_id51.prl",
        lighting_blobs(&lightmap, None, false),
    );
    let world = fixture.load(LightmapStreamingMode::Stream);
    assert!(world.has_portals);
    assert!(world.cell_residency_set.is_none());
    assert!(!world.lightmap_storage().is_streaming());
    assert_eq!(world.gpu_lighting_payloads.blocks.len(), 2);
}

#[test]
fn requested_all_resident_reads_the_whole_sections_even_when_the_level_could_stream() {
    let lightmap = lightmap_section(&[(8, 4), (4, 4)]);
    let shadowmask = shadowmask_section(&[(8, 4), (4, 4)]);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_requested_all_resident.prl",
        lighting_blobs(&lightmap, Some(&shadowmask), true),
    );
    let world = fixture.load(LightmapStreamingMode::AllResident);
    assert!(!world.lightmap_storage().is_streaming());
    assert_eq!(world.gpu_lighting_payloads.blocks.len(), 2);
    let reads = world
        .prl_read_counters()
        .expect("loaded through the reader");
    assert_eq!(reads.section_bytes(LIGHTMAP), lightmap.byte_len() as u64);
    assert_eq!(
        reads.section_bytes(SHADOWMASK),
        shadowmask.byte_len() as u64
    );
}

#[test]
fn zero_block_level_stays_in_placeholder_mode_when_streaming_is_requested() {
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_zero_blocks.prl",
        lighting_blobs(&LightmapSection::empty(2), None, true),
    );
    let world = fixture.load(LightmapStreamingMode::Stream);
    assert!(!world.lightmap_storage().is_streaming());
    assert_eq!(world.lightmap.as_ref().map(|i| i.records.len()), Some(0));
    assert!(world.gpu_lighting_payloads.blocks.is_empty());
}

// ---- Streaming load holds only the indexes ----

#[test]
fn streaming_load_reads_exactly_the_id22_and_id42_index_prefixes() {
    let extents = [(8, 4), (4, 8)];
    let lightmap = lightmap_section(&extents);
    let shadowmask = shadowmask_section(&extents);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_index_only.prl",
        lighting_blobs(&lightmap, Some(&shadowmask), true),
    );
    let world = fixture.load(LightmapStreamingMode::Stream);

    let manifest = world
        .lightmap_stream_manifest()
        .expect("portals, id 51 and blocks select streaming");
    assert!(
        world.gpu_lighting_payloads.blocks.is_empty(),
        "no block payload is resident after a streaming load"
    );
    assert_eq!(world.lightmap, Some(lightmap.index()));
    assert_eq!(manifest.lightmap_index(), &lightmap.index());
    assert_eq!(manifest.block_count(), 2);

    let reads = world
        .prl_read_counters()
        .expect("loaded through the reader");
    assert!(Arc::ptr_eq(reads, manifest.read_counters()));
    assert_eq!(
        reads.section_bytes(LIGHTMAP),
        lightmap.index().header.index_byte_len().unwrap()
    );
    assert_eq!(
        reads.section_bytes(SHADOWMASK),
        shadowmask.index().index_byte_len() as u64,
        "id 42's prefix is read as an index only; no block blob is fetched"
    );
}

#[test]
fn a_pair_read_adds_exactly_its_two_ranges_to_the_section_counters() {
    let extents = [(8, 4), (4, 8)];
    let lightmap = lightmap_section(&extents);
    let shadowmask = shadowmask_section(&extents);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_pair_read.prl",
        lighting_blobs(&lightmap, Some(&shadowmask), true),
    );
    let manifest = fixture.manifest();
    let reads = manifest.read_counters().clone();
    let before = (
        reads.section_bytes(LIGHTMAP),
        reads.section_bytes(SHADOWMASK),
    );

    let ranges = manifest.block_file_ranges(1).unwrap();
    let shadowmask_range = ranges.shadowmask.clone().expect("id 42 kept");
    let payload = manifest.read_block_pair(1).unwrap();

    assert_eq!(payload, expected_payload(&lightmap, Some(&shadowmask), 1));
    assert_eq!(
        reads.section_bytes(LIGHTMAP) - before.0,
        range_len(&ranges.lightmap)
    );
    assert_eq!(
        reads.section_bytes(SHADOWMASK) - before.1,
        range_len(&shadowmask_range)
    );
    let record = lightmap.index().records[1];
    assert_eq!(
        range_len(&ranges.lightmap),
        u64::from(record.irradiance.len + record.direction.len)
    );
}

#[test]
fn pair_ranges_are_absolute_file_offsets_of_each_blob_pair() {
    let extents = [(8, 4), (4, 4)];
    let lightmap = lightmap_section(&extents);
    let shadowmask = shadowmask_section(&extents);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_pair_ranges.prl",
        lighting_blobs(&lightmap, Some(&shadowmask), true),
    );
    let manifest = fixture.manifest();
    let file = std::fs::read(&fixture.0).unwrap();
    for block in 0..2u32 {
        let ranges = manifest.block_file_ranges(block).unwrap();
        let expected = expected_payload(&lightmap, Some(&shadowmask), block as usize);
        let lm = &file[ranges.lightmap.start as usize..ranges.lightmap.end as usize];
        assert_eq!(lm, [expected.irradiance, expected.direction].concat());
        let sm = ranges.shadowmask.unwrap();
        let [group_a, group_b] = expected.shadowmask.unwrap();
        assert_eq!(
            &file[sm.start as usize..sm.end as usize],
            [group_a, group_b].concat()
        );
    }
    assert!(manifest.block_file_ranges(2).is_err());
}

#[test]
fn span_read_accepts_a_coalesced_span_across_the_id22_id42_boundary() {
    let extents = [(8, 4), (4, 4)];
    let lightmap = lightmap_section(&extents);
    let shadowmask = shadowmask_section(&extents);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_coalesced_span.prl",
        lighting_blobs(&lightmap, Some(&shadowmask), true),
    );
    let manifest = fixture.manifest();
    let reads = manifest.read_counters().clone();
    let before = (
        reads.section_bytes(LIGHTMAP),
        reads.section_bytes(SHADOWMASK),
    );

    // The last id-22 block's range through the first id-42 block's range:
    // the tail of id 22, the head of id 42 (its index), and block 0's groups.
    let tail = manifest.block_file_ranges(1).unwrap().lightmap;
    let head = manifest.block_file_ranges(0).unwrap().shadowmask.unwrap();
    let lightmap_section = manifest.lightmap_section_range();
    let shadowmask_section = manifest.shadowmask_section_range().unwrap();
    assert_eq!(tail.end, lightmap_section.end, "block 1 ends id 22");
    assert_eq!(lightmap_section.end, shadowmask_section.start, "adjacent");

    let span = tail.start..head.end;
    let bytes = manifest.read_file_span(span.clone()).unwrap();
    let file = std::fs::read(&fixture.0).unwrap();
    assert_eq!(bytes, file[span.start as usize..span.end as usize]);
    assert_eq!(
        reads.section_bytes(LIGHTMAP) - before.0,
        tail.end - tail.start
    );
    assert_eq!(
        reads.section_bytes(SHADOWMASK) - before.1,
        head.end - shadowmask_section.start
    );
}

#[test]
fn span_read_rejects_ranges_outside_the_id22_id42_region_before_reading() {
    let extents = [(8, 4)];
    let lightmap = lightmap_section(&extents);
    let shadowmask = shadowmask_section(&extents);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_span_reject.prl",
        lighting_blobs(&lightmap, Some(&shadowmask), true),
    );
    let manifest = fixture.manifest();
    let region = manifest.span_region();
    assert_eq!(region.start, manifest.lightmap_section_range().start);
    assert_eq!(region.end, manifest.shadowmask_section_range().unwrap().end);
    let total = manifest.read_counters().total_bytes();

    for span in [
        region.start - 1..region.start + 4,
        region.end - 4..region.end + 1,
        region.start + 8..region.start + 4,
    ] {
        let error = manifest.read_file_span(span.clone()).unwrap_err();
        assert!(
            error.to_string().contains("outside the id-22/42 region"),
            "{span:?}: {error}"
        );
    }
    assert_eq!(manifest.read_counters().total_bytes(), total, "no read");
    assert_eq!(
        manifest.read_file_span(region.clone()).unwrap().len() as u64,
        range_len(&region)
    );
}

#[test]
fn pair_bytes_of_the_wrong_length_are_rejected() {
    let extents = [(8, 4)];
    let lightmap = lightmap_section(&extents);
    let shadowmask = shadowmask_section(&extents);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_pair_len.prl",
        lighting_blobs(&lightmap, Some(&shadowmask), true),
    );
    let manifest = fixture.manifest();
    let ranges = manifest.block_file_ranges(0).unwrap();
    let lightmap_bytes = manifest.read_file_span(ranges.lightmap.clone()).unwrap();
    let shadowmask_bytes = manifest
        .read_file_span(ranges.shadowmask.clone().unwrap())
        .unwrap();
    let mut short = shadowmask_bytes.clone();
    short.pop();
    assert!(
        manifest
            .payload_from_pair_bytes(0, lightmap_bytes.clone(), Some(short))
            .is_err()
    );
    assert!(
        manifest
            .payload_from_pair_bytes(0, lightmap_bytes.clone(), None)
            .is_err(),
        "a level keeping id 42 needs both halves"
    );
    assert_eq!(
        manifest
            .payload_from_pair_bytes(0, lightmap_bytes, Some(shadowmask_bytes))
            .unwrap(),
        expected_payload(&lightmap, Some(&shadowmask), 0)
    );
}

/// `lightmap` and `shadowmask` with every stored plane coded as zstd frames.
fn coded(
    mut lightmap: LightmapSection,
    mut shadowmask: ShadowmaskAtlasSection,
) -> (LightmapSection, ShadowmaskAtlasSection) {
    use postretro_level_format::coded_plane::{BlockCodec, encode_plane};
    for block in &mut lightmap.blocks {
        block.codec = BlockCodec::Zstd;
        block.irradiance = encode_plane(BlockCodec::Zstd, &block.irradiance);
        block.direction = encode_plane(BlockCodec::Zstd, &block.direction);
    }
    for (planes, codec) in shadowmask.blocks.iter_mut().zip(&mut shadowmask.codecs) {
        *codec = BlockCodec::Zstd;
        for plane in planes.iter_mut().filter(|plane| !plane.is_empty()) {
            *plane = encode_plane(BlockCodec::Zstd, plane);
        }
    }
    (lightmap, shadowmask)
}

// A streamed pair reads its stored ranges and decodes them, split per
// plane, to exactly what the all-resident load decodes; a corrupt frame in
// either half fails the pair by name.
#[test]
fn a_streamed_coded_pair_decodes_to_the_all_resident_payload() {
    let extents = [(16, 8), (8, 16)];
    let (raw_lightmap, mut raw_shadowmask) =
        (lightmap_section(&extents), shadowmask_section(&extents));
    raw_shadowmask.blocks[1][0].clear();
    let (lightmap, shadowmask) = coded(raw_lightmap.clone(), raw_shadowmask.clone());
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_coded_pair.prl",
        lighting_blobs(&lightmap, Some(&shadowmask), true),
    );
    let all_resident = fixture.load(LightmapStreamingMode::AllResident);
    let manifest = fixture.manifest();
    for block in 0..2u32 {
        let ranges = manifest.block_file_ranges(block).unwrap();
        let record = lightmap.index().records[block as usize];
        assert_eq!(
            range_len(&ranges.lightmap),
            u64::from(record.irradiance.len + record.direction.len),
            "a pair reads its stored bytes"
        );
        let payload = manifest.read_block_pair(block).unwrap();
        assert_eq!(
            payload,
            expected_payload(&raw_lightmap, Some(&raw_shadowmask), block as usize)
        );
        assert_eq!(
            payload,
            all_resident.gpu_lighting_payloads.blocks[block as usize]
        );
    }

    let ranges = manifest.block_file_ranges(0).unwrap();
    let lightmap_bytes = manifest.read_file_span(ranges.lightmap).unwrap();
    let shadowmask_bytes = manifest.read_file_span(ranges.shadowmask.unwrap()).unwrap();
    let mut corrupt = lightmap_bytes.clone();
    corrupt[3] ^= 0x01;
    let error = manifest
        .payload_from_pair_bytes(0, corrupt, Some(shadowmask_bytes.clone()))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("lightmap block 0 irradiance plane failed to decode"),
        "{error}"
    );
    let mut corrupt = shadowmask_bytes;
    let last = corrupt.len() - 1;
    corrupt[last] ^= 0x01;
    let error = manifest
        .payload_from_pair_bytes(0, lightmap_bytes, Some(corrupt))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("shadowmask block 0 group B plane failed to decode"),
        "{error}"
    );
}

// ---- One-block level streams ----

#[test]
fn one_block_level_streams_an_index_of_one_record_and_reads_its_pair_on_demand() {
    let lightmap = lightmap_section(&[(8, 4)]);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_one_block.prl",
        lighting_blobs(&lightmap, None, true),
    );
    let world = fixture.load(LightmapStreamingMode::Stream);
    let manifest = world.lightmap_stream_manifest().expect("one block streams");
    assert_eq!(manifest.lightmap_index().records.len(), 1);
    assert!(manifest.shadowmask_index().is_none());
    assert!(world.gpu_lighting_payloads.blocks.is_empty());

    let reads = manifest.read_counters();
    let index_len = lightmap.index().header.index_byte_len().unwrap();
    assert_eq!(reads.section_bytes(LIGHTMAP), index_len);
    let ranges = manifest.block_file_ranges(0).unwrap();
    assert_eq!(ranges.shadowmask, None);
    assert_eq!(
        manifest.read_block_pair(0).unwrap(),
        expected_payload(&lightmap, None, 0)
    );
    assert_eq!(
        reads.section_bytes(LIGHTMAP),
        index_len + range_len(&ranges.lightmap),
        "the whole section: its index plus its one block"
    );
    assert_eq!(
        index_len + range_len(&ranges.lightmap),
        lightmap.byte_len() as u64
    );
}

// ---- Lifetime ----

#[test]
fn dropping_the_world_releases_the_manifest_and_the_retained_file() {
    let lightmap = lightmap_section(&[(8, 4), (4, 4)]);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_release.prl",
        lighting_blobs(&lightmap, None, true),
    );
    let world = fixture.load(LightmapStreamingMode::Stream);
    let manifest = Arc::downgrade(world.lightmap_stream_manifest().unwrap());
    let file = Arc::downgrade(manifest.upgrade().unwrap().retained_file());
    drop(world);
    assert!(manifest.upgrade().is_none());
    assert!(file.upgrade().is_none(), "no other owner holds the file");
}

#[test]
fn drain_batches_validate_against_the_manifest_block_count_and_tag() {
    let lightmap = lightmap_section(&[(8, 4), (4, 4)]);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_drain_identity.prl",
        lighting_blobs(&lightmap, None, true),
    );
    let world = fixture.load(LightmapStreamingMode::Stream);
    let manifest = world.lightmap_stream_manifest().unwrap();
    let mut batch = LightmapDrainBatch {
        generation: 1,
        content_tag: manifest.content_tag(),
        target_remove: vec![1],
        ..Default::default()
    };
    manifest.validate_drain_batch(&batch).unwrap();
    batch.target_remove = vec![2];
    assert!(manifest.validate_drain_batch(&batch).is_err());
    batch.target_remove.clear();
    batch.content_tag = [0; 32];
    assert!(manifest.validate_drain_batch(&batch).is_err());
}

// ---- Load checks both modes share ----

const BOTH_MODES: [LightmapStreamingMode; 2] = [
    LightmapStreamingMode::AllResident,
    LightmapStreamingMode::Stream,
];

fn load_error(fixture: &Fixture, lightmap: LightmapStreamingMode) -> String {
    let path = fixture.0.to_str().unwrap();
    match load_prl_with_modes_for_test(path, ShStreamingMode::Off, lightmap) {
        Ok(_) => panic!("{path}: {lightmap:?} load must fail"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn both_load_modes_carry_the_id22_header_mode_into_the_world() {
    let mut lightmap = lightmap_section(&[(8, 4), (4, 4)]);
    lightmap.mode = LightmapMode::Unshadowed;
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_header_mode.prl",
        lighting_blobs(&lightmap, None, true),
    );
    for requested in BOTH_MODES {
        let capture = LogCapture::start();
        let world = fixture.load(requested);
        assert_eq!(world.lightmap_storage().mode(), requested);
        assert_eq!(
            world.lightmap_mode,
            crate::LightmapMode::Unshadowed,
            "{requested:?}"
        );
        capture.assert_logged_once(Level::Warn, UNSHADOWED_WARNING);
    }
}

const UNSHADOWED_WARNING: &str = "lightmap mode Unshadowed is recorded but not honoured";

#[test]
fn a_shadowed_level_does_not_warn_about_the_lightmap_mode() {
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_shadowed_no_mode_warning.prl",
        lighting_blobs(&lightmap_section(&[(8, 4), (4, 4)]), None, true),
    );
    for requested in BOTH_MODES {
        let capture = LogCapture::start();
        let world = fixture.load(requested);
        assert_eq!(world.lightmap_mode, crate::LightmapMode::Shadowed);
        capture.assert_not_logged(Level::Warn, UNSHADOWED_WARNING);
    }
}

#[test]
fn both_load_modes_reject_a_block_cell_past_the_cells_table() {
    let mut lightmap = lightmap_section(&[(8, 4), (4, 4)]);
    lightmap.blocks[1].cell_id = FIXTURE_CELLS as u32;
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_cell_past_count.prl",
        lighting_blobs(&lightmap, None, true),
    );
    for requested in BOTH_MODES {
        let message = load_error(&fixture, requested);
        assert!(message.contains("Lightmap validation error"), "{message}");
        assert!(
            message.contains("block 1 names cell 2 past the 2-cell Cells table"),
            "{requested:?}: {message}"
        );
    }
}

#[test]
fn both_load_modes_accept_a_cell_owning_several_contiguous_blocks_and_one_owning_none() {
    for (name, cells) in [
        ("postretro_test_lm_stream_cell_three_blocks.prl", [0, 0, 1]),
        ("postretro_test_lm_stream_cell_no_blocks.prl", [1, 1, 1]),
    ] {
        let mut lightmap = lightmap_section(&[(8, 4), (4, 4), (4, 8)]);
        for (block, cell) in lightmap.blocks.iter_mut().zip(cells) {
            block.cell_id = cell;
        }
        let fixture = Fixture::with_portals(name, lighting_blobs(&lightmap, None, true));
        for requested in BOTH_MODES {
            let world = fixture.load(requested);
            assert_eq!(world.lightmap_storage().mode(), requested, "{name}");
        }
    }
}

#[test]
fn both_load_modes_reject_a_cell_whose_blocks_interleave_with_another_cells() {
    for (name, cells, expected) in [
        (
            "postretro_test_lm_stream_cell_interleaved.prl",
            &[0, 1, 0][..],
            "block 2 names cell 0, whose blocks began at block 0 and were interrupted by block 1",
        ),
        // A cell returning after another cell's multi-block run.
        (
            "postretro_test_lm_stream_cell_interleaved_runs.prl",
            &[0, 0, 1, 1, 0][..],
            "block 4 names cell 0, whose blocks began at block 0 and were interrupted by block 3",
        ),
    ] {
        let extents = vec![(4, 4); cells.len()];
        let mut lightmap = lightmap_section(&extents);
        for (block, &cell) in lightmap.blocks.iter_mut().zip(cells) {
            block.cell_id = cell;
        }
        let fixture = Fixture::with_portals(name, lighting_blobs(&lightmap, None, true));
        for requested in BOTH_MODES {
            let message = load_error(&fixture, requested);
            assert!(message.contains("Lightmap validation error"), "{message}");
            assert!(message.contains(expected), "{requested:?}: {message}");
        }
    }
}

#[test]
fn both_load_modes_name_a_shadowmask_with_fewer_blocks_than_the_lightmap() {
    // Id 42 sized for one block against id 22's two fails the owner-table
    // bound sized from id 22; the error still names the count.
    let lightmap = lightmap_section(&[(8, 4), (4, 4)]);
    let shadowmask = shadowmask_section(&[(8, 4)]);
    let fixture = Fixture::with_portals(
        "postretro_test_lm_stream_fewer_shadowmask_blocks.prl",
        lighting_blobs(&lightmap, Some(&shadowmask), true),
    );
    for requested in BOTH_MODES {
        let message = load_error(&fixture, requested);
        assert!(
            message.contains("shadowmask block count 1 does not match the lightmap's 2"),
            "{requested:?}: {message}"
        );
    }
}

#[test]
fn a_bogus_face_count_is_rejected_without_reading_the_owner_table() {
    let extents = [(8, 4), (4, 4)];
    let lightmap = lightmap_section(&extents);
    let mut shadowmask = shadowmask_section(&extents).to_bytes();
    // An owner table that fits the section whole, so a bare section-length
    // bound would fetch nearly all of id 42 before rejecting it.
    let bogus = ((shadowmask.len() - 16) / 8) as u32;
    shadowmask[4..8].copy_from_slice(&bogus.to_le_bytes());
    let mut blobs = lighting_blobs(&lightmap, None, true);
    blobs.push(blob(SectionId::ShadowmaskAtlas, shadowmask));
    let fixture = Fixture::with_portals("postretro_test_lm_stream_bogus_face_count.prl", blobs);

    let (file, meta) = read_container_positionally(fixture.0.to_str().unwrap()).unwrap();
    let container = PrlContainer::from_positional(file, meta, false);
    let (loaded, mut read) =
        read_lightmap_for_residency(&container, stream_inputs(), FIXTURE_CELLS).unwrap();
    let index = loaded.expect("fixture carries id 22").index;
    let message = match read.read_shadowmask(&container, Some(&index), FACE_FREE_BOUNDS) {
        Ok(_) => panic!("a face count that disagrees with id 17's must fail"),
        Err(error) => error.to_string(),
    };
    assert!(
        message.contains("ShadowmaskAtlas validation error"),
        "{message}"
    );
    // The same wording the all-resident parse reports, found from the header
    // alone: the face count is compared before the owner table is sized.
    assert!(
        message.contains(&format!(
            "shadowmask face count {bogus} does not match id 17's 0"
        )),
        "{message}"
    );
    let reads = container.read_counters().expect("positional reads count");
    assert_eq!(
        reads.section_bytes(SHADOWMASK),
        8,
        "only id 42's fixed header is read; no owner-table byte is"
    );
}

#[test]
fn the_lightmap_environment_gate_is_consulted_only_when_the_table_could_stream() {
    let lightmap = lightmap_section(&[(8, 4)]);
    let bad_value = || -> Result<LightmapStreamingMode, PrlLoadError> {
        Err(lightmap_stream_error(
            "bad POSTRETRO_LIGHTMAP_STREAMING value",
        ))
    };
    let table = |fixture: &Fixture| {
        let (_, meta) = read_container_positionally(fixture.0.to_str().unwrap()).unwrap();
        meta
    };

    let without_id51 = Fixture::with_portals(
        "postretro_test_lm_stream_gate_no_id51.prl",
        lighting_blobs(&lightmap, None, false),
    );
    assert_eq!(
        lightmap_mode_for_table(&table(&without_id51), bad_value).unwrap(),
        LightmapStreamingMode::Stream,
        "a level that can never stream ignores the variable"
    );

    let streamable = Fixture::with_portals(
        "postretro_test_lm_stream_gate_streamable.prl",
        lighting_blobs(&lightmap, None, true),
    );
    assert!(lightmap_mode_for_table(&table(&streamable), bad_value).is_err());
}

// ---- Production-default modes over the committed id-49/50/51 fixture ----

/// Carries ids 49, 50 and 51, portals, and a zero-block id 22 (no static
/// lights), so lightmaps stay in placeholder mode whatever is requested.
fn hinted_door_fixture() -> String {
    concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/dev/maps/test-fixtures/sh-streaming-hinted-door.prl"
    )
    .to_owned()
}

fn assert_placeholder_lightmap_behind_the_residency_rule(world: &LevelWorld) {
    assert!(world.has_portals);
    assert!(world.cell_residency_set.is_some());
    assert_eq!(world.lightmap.as_ref().map(|i| i.records.len()), Some(0));
    assert!(!world.lightmap_storage().is_streaming());
    assert!(world.gpu_lighting_payloads.blocks.is_empty());
}

#[test]
fn sh_off_with_lightmap_stream_loads_the_hinted_door_fixture() {
    let world = load_prl_with_modes_for_test(
        &hinted_door_fixture(),
        ShStreamingMode::Off,
        LightmapStreamingMode::Stream,
    )
    .expect("SH off with lightmap streaming loads");
    assert!(matches!(world.sh_storage(), ShStorage::Legacy));
    assert_placeholder_lightmap_behind_the_residency_rule(&world);
    assert!(
        world.prl_read_counters().is_some(),
        "the loader read through the retained file"
    );
}

#[test]
fn named_streaming_modes_decide_how_one_level_loads() {
    let load = |sh| {
        let modes = crate::StreamingModes {
            sh,
            lightmap: LightmapStreamingMode::Stream,
            probes: crate::ReflectionProbeStreamingMode::Stream,
        };
        crate::load_prl_with_streaming_modes(&hinted_door_fixture(), modes)
            .unwrap_or_else(|error| panic!("{sh:?}: {error}"))
    };
    for streamed in [ShStreamingMode::SyncProof, ShStreamingMode::Async] {
        assert!(load(streamed).sh_stream_manifest().is_some());
    }
    assert!(load(ShStreamingMode::Off).sh_stream_manifest().is_none());
}

#[test]
fn sh_sync_proof_with_lightmap_stream_loads_the_hinted_door_fixture_on_one_file() {
    let world = load_prl_with_modes_for_test(
        &hinted_door_fixture(),
        ShStreamingMode::SyncProof,
        LightmapStreamingMode::Stream,
    )
    .expect("SH sync-proof with lightmap streaming loads");
    let sh = world.sh_stream_manifest().expect("SH streams from id 50");
    assert_placeholder_lightmap_behind_the_residency_rule(&world);
    // The loader read id 22 through the handle SH's manifest retains: one
    // file for both resources, which a streaming lightmap manifest shares.
    let reads = world.prl_read_counters().expect("positional load");
    assert!(Arc::ptr_eq(reads, sh.retained_file().read_counters()));
    assert!(reads.section_bytes(LIGHTMAP) > 0);
}

// Real map, owner-run: a coded bake and a `--section-codec raw` bake
// of one map decode to identical texels, and the coded bake's streamed pairs
// decode to exactly its all-resident payloads. Point `POSTRETRO_CODED_PRL` and
// `POSTRETRO_RAW_PRL` at the two bakes and run with `--ignored`. SH loads in
// the default mode, so default bakes (no SH bodies) load.
#[test]
#[ignore = "needs two bakes of one map; see the comment"]
fn coded_sections_decode_identical_through_every_load_path() {
    let path = |var: &str| std::env::var(var).unwrap_or_else(|_| panic!("{var} names a baked PRL"));
    let (coded_path, raw_path) = (path("POSTRETRO_CODED_PRL"), path("POSTRETRO_RAW_PRL"));
    let load = |path: &str, mode| {
        load_prl_with_modes_for_test(path, ShStreamingMode::Async, mode)
            .unwrap_or_else(|error| panic!("{path}: {error}"))
    };
    let coded = load(&coded_path, LightmapStreamingMode::AllResident);
    let raw = load(&raw_path, LightmapStreamingMode::AllResident);
    let blocks = &coded.gpu_lighting_payloads.blocks;
    assert!(!blocks.is_empty(), "the map bakes lightmap blocks");
    assert_eq!(blocks.len(), raw.gpu_lighting_payloads.blocks.len());
    let mut hasher = blake3::Hasher::new();
    for (block, (coded, raw)) in blocks
        .iter()
        .zip(&raw.gpu_lighting_payloads.blocks)
        .enumerate()
    {
        assert_eq!(coded, raw, "block {block}: coded and raw bakes differ");
        hasher.update(&coded.irradiance);
        hasher.update(&coded.direction);
        for plane in coded.shadowmask.iter().flatten() {
            hasher.update(plane);
        }
    }
    drop(raw);

    let streamed = load(&coded_path, LightmapStreamingMode::Stream);
    let manifest = streamed
        .lightmap_stream_manifest()
        .expect("the coded bake streams its lightmap");
    for (block, resident) in blocks.iter().enumerate() {
        assert_eq!(
            &manifest.read_block_pair(block as u32).unwrap(),
            resident,
            "block {block}: streamed and all-resident decodes differ"
        );
    }
    println!(
        "coded-vs-raw: {} blocks identical on both load paths; payload blake3 {}",
        blocks.len(),
        hasher.finalize().to_hex()
    );
}
