//! End-to-end metadata-first fixture for the streamed SH loader.
//!
//! The fixture intentionally stays here, rather than in `prl_loader`'s broad
//! legacy suite: it constructs id 49/id 50 directly through `level-format` and
//! makes the streaming ownership contract apparent at the test boundary.

use std::ops::Range;
use std::path::PathBuf;

use postretro_level_format::alpha_lights::{
    ALPHA_LIGHT_LEAF_UNASSIGNED, AlphaFalloffModel, AlphaLightRecord, AlphaLightType,
    AlphaLightsSection, AlphaShadowType,
};
use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::AnimatedBillboardDirectScatterDeltaVolumesSection;
use postretro_level_format::animated_direct_sh_delta_volumes::AnimatedDirectShDeltaVolumesSection;
use postretro_level_format::billboard_direct_scatter_volume::{
    BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16, BillboardDirectScatterVolumeSection,
};
use postretro_level_format::bvh::BvhSection;
use postretro_level_format::cell_locator::{
    CellLocatorChild, CellLocatorNodeRecord, CellLocatorSection,
};
use postretro_level_format::cells::{CellRecord, CellsSection};
use postretro_level_format::cluster_directory::{
    CLUSTER_DIRECTORY_CONTAINER_VERSION, ClusterDirectorySection, ClusterDirectoryShInventory,
    ClusterDirectoryValidationInputs, ClusterRecord, ShMandatoryBoundEntry, ShMandatoryBoundFamily,
    populate_canonical_resource_ranges,
};
use postretro_level_format::cluster_sh_payloads::{
    CLUSTER_SH_PAYLOADS_CONTAINER_VERSION, CLUSTER_SH_PAYLOADS_VERSION,
    CLUSTER_SH_SPARSE_ROW_RECORD_SIZE, ClusterShPayloadsHeader, ClusterShPayloadsIndexRecord,
    ClusterShPayloadsSection, ClusterShPayloadsSourceRecord, ClusterShPayloadsValidationInputs,
    cluster_sh_isolated_atlas_array_layout, source_metadata_from_sections, store_chunk,
};
use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::delta_sh_volumes::{AFFINITY_FACTOR, DeltaShVolumesSection};
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::fog_volumes::FogVolumesSection;
use postretro_level_format::geometry::{GEOMETRY_CONTAINER_VERSION, GeometrySection};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;
use postretro_level_format::mover_probe_channel::MoverProbeChannelSection;
use postretro_level_format::octahedral::{MAX_SH_ATLAS_DIMENSION, irradiance_atlas_array_layout};
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::sh_body::ShBodyPresence;
use postretro_level_format::sh_volume::{
    AnimationDescriptor, OCTAHEDRAL_PROBE_STRIDE, OctahedralShProbe, OctahedralShVolumeSection,
};
use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
use postretro_level_format::{SectionBlob, SectionId, read_container, write_prl};

use std::sync::Arc;

use postretro_level_format::animated_billboard_direct_scatter_delta_volumes::MAX_ANIMATED_BILLBOARD_DIRECT_SCATTER_SECTION_BYTES;
use postretro_level_format::sh_body::{
    SH_BODY_SECTIONS, read_sh_body_presence, sh_body_header_len,
};

use crate::lightmap_stream::LightmapStreamingMode;
use crate::prl_loader::MAX_DELTA_SECTION_BINDING_BYTES;
use crate::prl_loader::load_prl_with_streaming_mode_for_test;
use crate::prl_loader::staged_tests::assert_worlds_match_across_layouts;
use crate::prl_streaming::{ModeSource, load_prl_with_modes};
use crate::sh_stream::{ShStreamingMode, observe_positional_reads};
use crate::{LoadProgress, PrlLoadError, ShStorage};

const GRID_DIMENSIONS: [u32; 3] = [16, 16, 4];
const AFFINITY_DIMENSIONS: [u32; 3] = [4, 4, 1];
const PROBE_COUNT: u32 = 16 * 16 * 4;
const AFFINITY_COUNT: u32 = 4 * 4;
const STORED_TILES: u32 = PROBE_COUNT;

pub(crate) const STREAM_FIXTURE_GRID: [u32; 3] = GRID_DIMENSIONS;

pub(crate) struct StreamFixture {
    _directory: tempfile::TempDir,
    pub(crate) path: PathBuf,
    large_atlas_bytes: usize,
    id50_metadata_len: usize,
}

#[test]
fn stream_mode_keeps_large_sh_bodies_in_the_prl_and_retains_only_metadata() {
    let fixture = write_stream_fixture(Id50Body::Valid);
    assert!(
        fixture.large_atlas_bytes >= 256 * 1024,
        "the fixture must make an eager id-34 body read observable"
    );

    let (streamed, report) = observe_positional_reads(streamed_body_ranges(&fixture), || {
        load_prl_with_streaming_mode_for_test(
            fixture.path.to_str().unwrap(),
            ShStreamingMode::Async,
        )
    });
    assert!(
        report.forbidden_reads.is_empty(),
        "streaming load read legacy SH body range(s): {:?}",
        report.forbidden_reads
    );
    let streamed = streamed.unwrap();
    let manifest = streamed.sh_stream_manifest().unwrap();

    assert!(matches!(streamed.sh_storage(), ShStorage::Streaming(_)));
    assert_eq!(manifest.cluster_count(), 2);
    assert_eq!(manifest.base().grid_dimensions, GRID_DIMENSIONS);
    assert_eq!(manifest.base().probes.len(), PROBE_COUNT as usize);
    assert_eq!(streamed.animation_descriptors().len(), 1);
    assert_eq!(streamed.animated_direct_descriptor_indices(), &[0]);
    assert_eq!(streamed.animated_direct_affinity_lights(), &[0]);
    assert_eq!(streamed.entity_shadow_lights(), &[0]);
    assert!(manifest.sources().indirect_delta.is_some());
    assert!(manifest.sources().direct.is_some());
    assert!(manifest.sources().direct_delta.is_some());
    assert!(manifest.sources().animated_direct_delta.is_some());
    assert_eq!(
        manifest
            .sources()
            .direct_delta
            .as_ref()
            .unwrap()
            .affinity_lights,
        &[0]
    );
    assert_eq!(
        manifest.cluster_adjacency(),
        &[Vec::<u32>::new(), Vec::new()]
    );
    assert_ne!(manifest.content_tag(), [0; 32]);

    // The raw legacy storage fields are deliberately empty in stream mode.
    // Retaining any of these values would retain the corresponding large
    // payload body instead of the projection held by `ShStreamManifest`.
    assert!(streamed.sh_volume.is_none());
    assert!(streamed.delta_sh_volumes.is_none());
    assert!(streamed.direct_sh_volume.is_none());
    assert!(streamed.direct_sh_delta_volumes.is_none());
    assert!(streamed.animated_direct_sh_delta_volumes.is_none());
    assert!(streamed.sh_volume().is_none());
    assert!(streamed.direct_sh_volume().is_none());

    // Scatter keeps its established global-probe addressing and therefore
    // remains whole-resident. This also proves the streamed id-34 projection
    // still cross-validates both id-34+47 and id-45+48 pairs.
    assert_eq!(
        streamed
            .billboard_direct_scatter_volume()
            .unwrap()
            .scatter_rgba
            .len(),
        PROBE_COUNT as usize * 4
    );
    assert!(
        streamed
            .animated_billboard_direct_scatter_delta_volumes()
            .is_some()
    );

    // The `off` escape is selected only after the same id-49/id-50 pair has
    // validated, then retains legacy bodies as its compatibility contract.
    let legacy =
        load_prl_with_streaming_mode_for_test(fixture.path.to_str().unwrap(), ShStreamingMode::Off)
            .unwrap();
    assert!(matches!(legacy.sh_storage(), ShStorage::Legacy));
    assert_eq!(
        legacy.sh_volume().unwrap().compact_atlas.len(),
        fixture.large_atlas_bytes
    );
    assert_eq!(
        legacy.direct_sh_volume().unwrap().atlas.len(),
        fixture.large_atlas_bytes
    );
    assert!(legacy.delta_sh_volumes().is_some());
    assert!(legacy.direct_sh_delta_volumes().is_some());
    assert!(legacy.animated_direct_sh_delta_volumes().is_some());
    assert_eq!(legacy.entity_shadow_lights(), &[0]);
    assert_eq!(legacy.animation_descriptors().len(), 1);
    assert_eq!(legacy.animated_direct_descriptor_indices(), &[0]);
    assert_eq!(legacy.animated_direct_affinity_lights(), &[0]);
}

fn section_size(fixture: &StreamFixture, section: SectionId) -> u64 {
    let mut file = std::fs::File::open(&fixture.path).unwrap();
    read_container(&mut file)
        .unwrap()
        .find_section(section as u32)
        .unwrap()
        .size
}

fn sh_body_presence(fixture: &StreamFixture, section: SectionId) -> ShBodyPresence {
    let data = std::fs::read(&fixture.path).unwrap();
    let table = read_container(&mut std::io::Cursor::new(&data)).unwrap();
    let entry = table.find_section(section as u32).unwrap();
    read_sh_body_presence(section, &data[entry.offset as usize..]).unwrap()
}

fn sh_body_ids(omitted: &[SectionId]) -> Vec<u32> {
    SH_BODY_SECTIONS
        .into_iter()
        .filter(|section| omitted.contains(section))
        .map(|section| section as u32)
        .collect()
}

// A default bake omits the five SH bodies; streaming takes payload from id 50
// and must load the level exactly as it loads one that carries them.
#[test]
fn streaming_loads_omitted_sh_bodies_as_it_loads_present_ones() {
    let present = write_stream_fixture(Id50Body::Valid);
    let omitted = write_stream_fixture_omitting(&SH_BODY_SECTIONS);
    for section in SH_BODY_SECTIONS {
        assert_eq!(sh_body_presence(&omitted, section), ShBodyPresence::Omitted);
        assert!(
            section_size(&omitted, section) < section_size(&present, section),
            "{section:?} is written without its body"
        );
    }
    for mode in [ShStreamingMode::SyncProof, ShStreamingMode::Async] {
        let load = |fixture: &StreamFixture| {
            load_prl_with_streaming_mode_for_test(fixture.path.to_str().unwrap(), mode)
                .unwrap_or_else(|error| panic!("{mode:?}: {error}"))
        };
        let (with_bodies, without_bodies) = (load(&present), load(&omitted));
        assert!(matches!(
            without_bodies.sh_storage(),
            ShStorage::Streaming(_)
        ));
        assert_worlds_match_across_layouts(&without_bodies, &with_bodies);

        // The manifest reads each metadata byte once: a body-omitted section
        // is read whole, and no more, so the load's read plan stays a bound.
        let reads = without_bodies.prl_read_counters().unwrap();
        for section in SH_BODY_SECTIONS {
            assert_eq!(
                reads.section_bytes(section as u32),
                section_size(&omitted, section),
                "{mode:?}: {section:?} metadata reads"
            );
        }

        // Chunks address id 50 alone, so they decode alike.
        let (a, b) = (
            with_bodies.sh_stream_manifest().unwrap(),
            without_bodies.sh_stream_manifest().unwrap(),
        );
        for cluster in 0..a.cluster_count() {
            assert_eq!(
                format!("{:?}", a.read_and_decode_cluster(cluster).unwrap()),
                format!("{:?}", b.read_and_decode_cluster(cluster).unwrap()),
                "{mode:?}: cluster {cluster}"
            );
        }
    }
}

// `off` reads every body, so one omitted body refuses the whole load by name
// before any SH decode — never the soft "malformed -> disable" path that ids
// 41 and 45 take. Every load here is cross-checked against the staged parse.
#[test]
fn off_refuses_any_omitted_sh_body_by_name() {
    let cases = std::iter::once(SH_BODY_SECTIONS.to_vec())
        .chain(SH_BODY_SECTIONS.into_iter().map(|section| vec![section]));
    for omitted in cases {
        let fixture = write_stream_fixture_omitting(&omitted);
        let path = fixture.path.to_str().unwrap();
        let error = load_prl_with_streaming_mode_for_test(path, ShStreamingMode::Off)
            .expect_err("off cannot load an omitted body");
        let expected = sh_body_ids(&omitted);
        assert!(
            matches!(
                &error,
                PrlLoadError::ShBodiesOmitted { section_ids, streamable: true }
                    if *section_ids == expected
            ),
            "{omitted:?}: {error:?}"
        );
        let message = error.to_string();
        for id in &expected {
            assert!(message.contains(&format!("(id {id})")), "{message}");
        }
        for remedy in ["prl-build --whole-load-sh", "async", "sync-proof"] {
            assert!(message.contains(remedy), "{message}");
        }
        load_prl_with_streaming_mode_for_test(path, ShStreamingMode::SyncProof)
            .unwrap_or_else(|error| panic!("{omitted:?} streams: {error}"));
    }
}

// Without id 50 nothing can stream, so the only remedy is the rebake.
#[test]
fn a_level_without_id50_refuses_an_omitted_sh_body_whatever_the_mode() {
    let fixture = into_whole_load_fixture(write_stream_fixture_omitting(&[
        SectionId::DirectShDeltaVolumes,
    ]));
    for mode in [ShStreamingMode::Async, ShStreamingMode::Off] {
        let error = load_prl_with_streaming_mode_for_test(fixture.path.to_str().unwrap(), mode)
            .expect_err("a whole load cannot read an omitted body");
        assert!(
            matches!(
                &error,
                PrlLoadError::ShBodiesOmitted { section_ids, streamable: false }
                    if *section_ids == [SectionId::DirectShDeltaVolumes as u32]
            ),
            "{mode:?}: {error:?}"
        );
        let message = error.to_string();
        assert!(
            message.contains("DirectShDeltaVolumes (id 41)")
                && message.contains("no ClusterShPayloads")
                && message.contains("prl-build --whole-load-sh")
                && !message.contains("sync-proof"),
            "{message}"
        );
    }
}

// A whole SH load judges body presence from header prefixes on the retained
// file, before the image read or any container: a default bake under `off` is
// refused without reading the image or any SH body. Without id 50 nothing
// else reads the file, so each SH section gives up its header alone.
#[test]
fn off_refuses_a_default_bake_before_reading_its_image() {
    let streamable = write_stream_fixture_omitting(&SH_BODY_SECTIONS);
    let whole_only = into_whole_load_fixture(write_stream_fixture_omitting(&SH_BODY_SECTIONS));
    for (fixture, streamable) in [(&streamable, true), (&whole_only, false)] {
        let path = fixture.path.to_str().unwrap();
        let data = std::fs::read(path).unwrap();
        let table = read_container(&mut std::io::Cursor::new(&data)).unwrap();
        let (result, report) = observe_positional_reads(Vec::new(), || {
            load_prl_with_streaming_mode_for_test(path, ShStreamingMode::Off)
        });
        assert!(
            matches!(
                &result,
                Err(PrlLoadError::ShBodiesOmitted { section_ids, streamable: s })
                    if *section_ids == sh_body_ids(&SH_BODY_SECTIONS) && *s == streamable
            ),
            "{result:?}"
        );
        let read_in = |range: Range<u64>| -> u64 {
            report
                .reads
                .iter()
                .map(|read| {
                    read.end
                        .min(range.end)
                        .saturating_sub(read.start.max(range.start))
                })
                .sum()
        };
        let total: u64 = report.reads.iter().map(|read| read.end - read.start).sum();
        assert!(
            total < data.len() as u64 / 2,
            "streamable {streamable}: read {total} of {} bytes",
            data.len()
        );
        if streamable {
            // The manifest reads id 50's metadata, never its payloads.
            let payloads = table
                .find_section(SectionId::ClusterShPayloads as u32)
                .unwrap();
            let payload_start = payloads.offset + fixture.id50_metadata_len as u64;
            assert_eq!(read_in(payload_start..payloads.offset + payloads.size), 0);
        } else {
            for section in SH_BODY_SECTIONS {
                let entry = table.find_section(section as u32).unwrap();
                let header_len = sh_body_header_len(section).unwrap() as u64;
                assert_eq!(
                    read_in(entry.offset..entry.offset + entry.size),
                    header_len.min(entry.size),
                    "{section:?} gives up its header alone"
                );
            }
        }
    }
}

// A current-version header whose body-presence flag is neither 0 nor 1 fails
// every load by the flag's name: streaming meets it in the metadata readers,
// a whole load at the gate, never at a soft "malformed -> disable" path.
#[test]
fn an_invalid_sh_body_flag_fails_every_load_alike() {
    for section in [
        SectionId::DirectShDeltaVolumes,
        SectionId::AnimatedDirectShDeltaVolumes,
    ] {
        let streamable = write_stream_fixture(Id50Body::Valid);
        set_sh_body_flag(&streamable, section, 2);
        let whole_only = into_whole_load_fixture(write_stream_fixture(Id50Body::Valid));
        set_sh_body_flag(&whole_only, section, 2);
        for (fixture, mode) in [
            (&streamable, ShStreamingMode::Async),
            (&streamable, ShStreamingMode::SyncProof),
            (&streamable, ShStreamingMode::Off),
            (&whole_only, ShStreamingMode::Off),
        ] {
            let error = load_prl_with_streaming_mode_for_test(fixture.path.to_str().unwrap(), mode)
                .expect_err("an invalid flag is a hard failure");
            let message = error.to_string();
            assert!(
                matches!(error, PrlLoadError::FormatError(_))
                    && message.contains(&format!(
                        "section {} body-presence flag 2 is invalid",
                        section as u32
                    )),
                "{section:?} {mode:?}: {message}"
            );
        }
    }
}

/// Overwrite the body-presence flag of `section`, the last byte of its
/// fixed header (ids 27/41/45 carry it as a `u8`).
fn set_sh_body_flag(fixture: &StreamFixture, section: SectionId, flag: u8) {
    let mut data = std::fs::read(&fixture.path).unwrap();
    let table = read_container(&mut std::io::Cursor::new(&data)).unwrap();
    let entry = table.find_section(section as u32).unwrap();
    let at = entry.offset as usize + sh_body_header_len(section).unwrap() - 1;
    data[at] = flag;
    std::fs::write(&fixture.path, data).unwrap();
}

// The 128 MiB delta binding floor sizes a whole-loaded id 27/41/45 body.
// Streaming binds no whole section, so the floor never judges a streamed
// level, bodies or not; `off` meets an omitted body at the gate, never at the
// floor's soft degrade.
#[test]
fn the_delta_binding_floor_is_unchanged_by_omitted_sh_bodies() {
    let present = write_stream_fixture(Id50Body::Valid);
    let omitted = write_stream_fixture_omitting(&SH_BODY_SECTIONS);
    let load = |fixture: &StreamFixture, sh: ShStreamingMode, delta_floor: u64| {
        load_prl_with_modes(
            fixture.path.to_str().unwrap(),
            ModeSource::Injected {
                sh,
                lightmap: LightmapStreamingMode::AllResident,
            },
            delta_floor,
            MAX_ANIMATED_BILLBOARD_DIRECT_SCATTER_SECTION_BYTES,
            &Arc::new(LoadProgress::new()),
        )
    };
    for mode in [ShStreamingMode::SyncProof, ShStreamingMode::Async] {
        let reference = load(&present, mode, MAX_DELTA_SECTION_BINDING_BYTES).unwrap();
        for fixture in [&present, &omitted] {
            let tiny_floor = load(fixture, mode, 1).unwrap();
            assert_worlds_match_across_layouts(&tiny_floor, &reference);
        }
    }

    let degraded = load(&present, ShStreamingMode::Off, 1).unwrap();
    assert!(degraded.delta_sh_volumes().is_none());
    assert!(degraded.direct_sh_delta_volumes().is_none());
    assert!(degraded.animated_direct_sh_delta_volumes().is_none());
    let error = load(&omitted, ShStreamingMode::Off, 1).unwrap_err();
    assert!(
        matches!(error, PrlLoadError::ShBodiesOmitted { .. }),
        "{error:?}"
    );
}

#[test]
fn malformed_id50_with_a_valid_directory_is_rejected_before_off_mode() {
    let fixture = write_stream_fixture(Id50Body::Malformed);
    let error =
        load_prl_with_streaming_mode_for_test(fixture.path.to_str().unwrap(), ShStreamingMode::Off)
            .unwrap_err();

    assert!(
        error.to_string().contains("SH streaming validation error"),
        "id-50 validation must fail before the mode can choose legacy loading: {error}"
    );
}

// Row 13, on the streaming path: id 49's container check runs before its bytes
// are read here, and id 50's epoch check guards its own section.
#[test]
fn old_stream_section_versions_are_refused_by_name() {
    let old_directory = write_stream_fixture_with(
        Id50Body::Valid,
        DirectoryShape {
            container_version: 2,
            ..DirectoryShape::default()
        },
    );
    let old_payloads = write_stream_fixture(Id50Body::OldVersion);
    for (fixture, name) in [
        (old_directory, "ClusterDirectoryVersionMismatch"),
        (old_payloads, "ClusterShPayloadsVersionMismatch"),
    ] {
        for mode in [ShStreamingMode::Async, ShStreamingMode::Off] {
            let message =
                load_prl_with_streaming_mode_for_test(fixture.path.to_str().unwrap(), mode)
                    .unwrap_err()
                    .to_string();
            assert!(message.contains(name), "{message}");
            assert!(message.contains("re-bake the level"), "{message}");
        }
    }
}

// The renderer and controller read the tail from the loaded directory, so the
// bound must survive the streaming load unchanged.
#[test]
fn stream_load_hands_the_bound_tail_on_with_the_directory() {
    // The fixture streams ids 27, 41 and 45, at these rows of its resource table.
    let families = |worst_entries| {
        [0, 3, 4]
            .map(|resource_index| ShMandatoryBoundFamily {
                resource_index,
                worst_entries,
                worst_tile_f16: 5,
            })
            .to_vec()
    };
    let mandatory_bound = vec![
        ShMandatoryBoundEntry {
            lead: 160,
            worst_dense_slots: 11,
            worst_cell: 0,
            families: families(3),
        },
        ShMandatoryBoundEntry {
            lead: 320,
            worst_dense_slots: 13,
            worst_cell: 0,
            families: families(4),
        },
    ];
    let fixture = write_stream_fixture_with(
        Id50Body::Valid,
        DirectoryShape {
            mandatory_bound: mandatory_bound.clone(),
            ..DirectoryShape::default()
        },
    );
    let world = load_prl_with_streaming_mode_for_test(
        fixture.path.to_str().unwrap(),
        ShStreamingMode::Async,
    )
    .unwrap();
    assert_eq!(
        world.cluster_directory.unwrap().mandatory_bound,
        mandatory_bound
    );
}

#[cfg(unix)]
#[test]
fn manifest_reads_the_opened_file_after_its_diagnostic_path_is_replaced() {
    let fixture = write_stream_fixture(Id50Body::Valid);
    let streamed = load_prl_with_streaming_mode_for_test(
        fixture.path.to_str().unwrap(),
        ShStreamingMode::Async,
    )
    .unwrap();
    let manifest = streamed.sh_stream_manifest().unwrap().clone();
    let replacement = fixture.path.with_file_name("replacement.prl");

    std::fs::write(&replacement, b"not the retained PRL").unwrap();
    std::fs::rename(&replacement, &fixture.path).unwrap();

    assert_eq!(
        std::fs::read(&fixture.path).unwrap(),
        b"not the retained PRL"
    );
    let decoded = manifest.read_and_decode_cluster(0).unwrap();
    assert_eq!(decoded.cluster_id, 0);
    assert_eq!(decoded.blocks.len(), 6);
}

#[test]
fn sync_proof_manifest_reads_every_streamed_family_from_one_real_chunk() {
    let fixture = write_stream_fixture(Id50Body::Valid);
    let world = load_prl_with_streaming_mode_for_test(
        fixture.path.to_str().unwrap(),
        ShStreamingMode::SyncProof,
    )
    .unwrap();
    let manifest = world.sh_stream_manifest().unwrap();
    let decoded = manifest.read_and_decode_cluster(0).unwrap();
    let source_ids: Vec<_> = decoded
        .blocks
        .iter()
        .map(|block| block.section_id)
        .collect();
    assert_eq!(
        source_ids,
        vec![
            SectionId::DeltaShVolumes as u32,
            SectionId::OctahedralShVolume as u32,
            SectionId::OctahedralShVolume as u32,
            SectionId::DirectShVolume as u32,
            SectionId::DirectShDeltaVolumes as u32,
            SectionId::AnimatedDirectShDeltaVolumes as u32,
        ]
    );
    assert!(
        decoded
            .blocks
            .iter()
            .all(|block| !decoded.block_bytes(block).is_empty())
    );

    let empty = manifest.read_and_decode_cluster(1).unwrap();
    assert!(empty.blocks.is_empty());
    assert!(empty.bytes.is_empty());
}

#[cfg(unix)]
#[test]
fn delayed_positional_reader_decodes_the_same_verified_chunk() {
    use std::os::unix::fs::FileExt;
    use std::time::Duration;

    let fixture = write_stream_fixture(Id50Body::Valid);
    let world = load_prl_with_streaming_mode_for_test(
        fixture.path.to_str().unwrap(),
        ShStreamingMode::Async,
    )
    .unwrap();
    let manifest = world.sh_stream_manifest().unwrap();
    let bytes = manifest
        .read_encoded_cluster_with(0, |file, offset, len| {
            std::thread::sleep(Duration::from_millis(250));
            let mut bytes = vec![0; len as usize];
            let mut cursor = 0;
            while cursor < bytes.len() {
                let read = file.read_at(&mut bytes[cursor..], offset + cursor as u64)?;
                assert_ne!(read, 0);
                cursor += read;
            }
            Ok(bytes)
        })
        .unwrap();
    let decoded = manifest.decode_encoded_cluster(0, bytes).unwrap();
    assert_eq!(decoded.cluster_id, 0);
    assert_eq!(decoded.blocks.len(), 6);
    assert_eq!(
        decoded.bytes,
        manifest.read_and_decode_cluster(0).unwrap().bytes
    );
}

#[test]
fn chunk_file_range_is_absolute_and_empty_for_a_canonical_empty_cluster() {
    let fixture = write_stream_fixture(Id50Body::Valid);
    let world = load_prl_with_streaming_mode_for_test(
        fixture.path.to_str().unwrap(),
        ShStreamingMode::Async,
    )
    .unwrap();
    let manifest = world.sh_stream_manifest().unwrap();
    let id50 = manifest
        .container()
        .find_section(SectionId::ClusterShPayloads as u32)
        .unwrap();
    let region_start = id50.offset + fixture.id50_metadata_len as u64;
    let chunk_len = manifest.payloads().index[0].payload_len;

    let chunk = manifest.chunk_file_range(0).unwrap();
    assert_eq!(chunk, region_start..region_start + chunk_len);
    let empty = manifest.chunk_file_range(1).unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.start, chunk.end);
    assert!(manifest.chunk_file_range(2).is_err(), "unknown cluster");

    // The span read returns exactly the bytes the per-chunk decode verifies.
    let bytes = manifest.read_file_span(chunk).unwrap();
    let decoded = manifest.decode_encoded_cluster(0, bytes).unwrap();
    assert_eq!(decoded.blocks.len(), 6);
    assert!(manifest.read_file_span(empty).unwrap().is_empty());
}

#[test]
fn read_file_span_rejects_ranges_outside_the_id50_payload_region() {
    let fixture = write_stream_fixture(Id50Body::Valid);
    let world = load_prl_with_streaming_mode_for_test(
        fixture.path.to_str().unwrap(),
        ShStreamingMode::Async,
    )
    .unwrap();
    let manifest = world.sh_stream_manifest().unwrap();
    let id50 = manifest
        .container()
        .find_section(SectionId::ClusterShPayloads as u32)
        .unwrap();
    let region_start = id50.offset + fixture.id50_metadata_len as u64;
    let region_end = id50.offset + id50.size;

    let rejected = [
        // Starts inside the id-50 metadata prefix.
        region_start - 1..region_start + 4,
        // Runs past the end of the section.
        region_end - 4..region_end + 1,
        // Entirely before the section.
        0..8,
        // Reversed.
        region_start + 4..region_start,
    ];
    for range in rejected {
        let error = manifest.read_file_span(range.clone()).unwrap_err();
        assert!(
            format!("{error}").contains("outside the id-50 payload region"),
            "{range:?}: unexpected error {error}"
        );
    }
    assert_eq!(
        manifest
            .read_file_span(region_start..region_end)
            .unwrap()
            .len() as u64,
        region_end - region_start
    );
}

#[derive(Clone, Copy)]
pub(crate) enum Id50Body {
    /// Valid, its chunk stored raw (codec 0).
    Valid,
    /// Valid, its chunk stored as one zstd frame, as a default bake writes.
    Coded,
    /// Its chunk a zstd frame whose checksum fails, the index's length and
    /// hash re-stamped over those stored bytes: only the decode can tell.
    CorruptFrame,
    Malformed,
    /// Valid but for the previous internal version.
    OldVersion,
}

impl Id50Body {
    /// How the fixture stores its one chunk.
    fn chunk_codec(self) -> BlockCodec {
        match self {
            Self::Coded | Self::CorruptFrame => BlockCodec::Zstd,
            Self::Valid | Self::Malformed | Self::OldVersion => BlockCodec::Raw,
        }
    }
}

/// What a stream fixture's id 49 differs in from a current bake.
struct DirectoryShape {
    container_version: u16,
    mandatory_bound: Vec<ShMandatoryBoundEntry>,
}

impl Default for DirectoryShape {
    fn default() -> Self {
        Self {
            container_version: CLUSTER_DIRECTORY_CONTAINER_VERSION,
            mandatory_bound: Vec::new(),
        }
    }
}

pub(crate) fn write_stream_fixture(id50_body: Id50Body) -> StreamFixture {
    write_stream_fixture_with(id50_body, DirectoryShape::default())
}

fn write_stream_fixture_with(id50_body: Id50Body, shape: DirectoryShape) -> StreamFixture {
    write_stream_fixture_variant(id50_body, shape, |_| {}, Vec::new(), None, &[])
}

/// A valid stream fixture whose `omitted` SH sections (any of ids 27, 34, 35,
/// 41, 45) are written without their bodies, as a default bake writes them.
pub(crate) fn write_stream_fixture_omitting(omitted: &[SectionId]) -> StreamFixture {
    write_stream_fixture_variant(
        Id50Body::Valid,
        DirectoryShape::default(),
        |_| {},
        Vec::new(),
        None,
        omitted,
    )
}

/// A valid stream fixture whose id-34 base `edit_base` changes before every
/// dependent section is built from it, plus `extra_sections`.
pub(crate) fn write_stream_fixture_with_base(
    edit_base: impl FnOnce(&mut OctahedralShVolumeSection),
    extra_sections: Vec<SectionBlob>,
) -> StreamFixture {
    write_stream_fixture_variant(
        Id50Body::Valid,
        DirectoryShape::default(),
        edit_base,
        extra_sections,
        None,
        &[],
    )
}

/// [`write_stream_fixture_with_base`] whose ids 49 and 50 also list id 57
/// (`mover_channel`, as the compiler holds it, payload included) when a
/// payload of it streams: id 49 as an affinity-cell resource, id 50 as a
/// source whose one chunk carries its rows. The caller adds id 57's own
/// bytes through `extra_sections`.
pub(crate) fn write_stream_fixture_with_mover_channel(
    mover_channel: &MoverProbeChannelSection,
    extra_sections: Vec<SectionBlob>,
) -> StreamFixture {
    write_stream_fixture_with_mover_channel_body(mover_channel, extra_sections, Id50Body::Valid)
}

/// [`write_stream_fixture_with_mover_channel`] with id 50's chunk stored as
/// `id50_body` says.
pub(crate) fn write_stream_fixture_with_mover_channel_body(
    mover_channel: &MoverProbeChannelSection,
    extra_sections: Vec<SectionBlob>,
    id50_body: Id50Body,
) -> StreamFixture {
    write_stream_fixture_variant(
        id50_body,
        DirectoryShape::default(),
        |_| {},
        extra_sections,
        Some(mover_channel),
        &[],
    )
}

/// [`write_stream_fixture_with_base`] without ids 49 and 50: a level that can
/// only load its SH whole, through the id-34 body.
pub(crate) fn write_whole_load_fixture_with_base(
    edit_base: impl FnOnce(&mut OctahedralShVolumeSection),
    extra_sections: Vec<SectionBlob>,
) -> StreamFixture {
    into_whole_load_fixture(write_stream_fixture_with_base(edit_base, extra_sections))
}

/// `fixture` without ids 49 and 50, written beside it.
fn into_whole_load_fixture(mut fixture: StreamFixture) -> StreamFixture {
    let whole = fixture.path.with_file_name("whole-load.prl");
    let data = std::fs::read(&fixture.path).unwrap();
    let container = read_container(&mut std::io::Cursor::new(&data)).unwrap();
    let sections: Vec<SectionBlob> = container
        .sections
        .iter()
        .filter(|entry| {
            entry.section_id != SectionId::ClusterDirectory as u32
                && entry.section_id != SectionId::ClusterShPayloads as u32
        })
        .map(|entry| SectionBlob {
            section_id: entry.section_id,
            version: entry.version,
            data: data[entry.offset as usize..(entry.offset + entry.size) as usize].to_vec(),
        })
        .collect();
    let mut file = std::fs::File::create(&whole).unwrap();
    write_prl(&mut file, &sections).unwrap();
    fixture.path = whole;
    fixture
}

fn write_stream_fixture_variant(
    id50_body: Id50Body,
    shape: DirectoryShape,
    edit_base: impl FnOnce(&mut OctahedralShVolumeSection),
    extra_sections: Vec<SectionBlob>,
    mover_channel: Option<&MoverProbeChannelSection>,
    omitted_bodies: &[SectionId],
) -> StreamFixture {
    let mover_channel = mover_channel.filter(|section| section.streams());
    let body = |section: SectionId| {
        if omitted_bodies.contains(&section) {
            ShBodyPresence::Omitted
        } else {
            ShBodyPresence::Present
        }
    };
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("cluster-stream.prl");
    let cells = fixture_cells();
    let portals = PortalsSection {
        vertices: Vec::new(),
        portals: Vec::new(),
    };
    let bvh = BvhSection {
        nodes: Vec::new(),
        leaves: Vec::new(),
        root_node_index: 0,
    };
    let locator = fixture_locator();
    let mut base = large_base_section();
    edit_base(&mut base);
    let direct = direct_section(&base);
    let indirect_delta = indirect_delta_section();
    let direct_delta = direct_delta_section();
    let animated_direct_delta = animated_direct_delta_section();
    let billboard = billboard_section();
    let animated_billboard = animated_billboard_section();
    let alpha_lights = fixture_alpha_lights();
    let shadow_selection = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let mut cluster_directory = cluster_directory(
        &cells,
        &portals,
        &bvh,
        &locator,
        &base,
        &direct,
        &indirect_delta,
        &shadow_selection,
        &direct_delta,
        &animated_direct_delta,
        &billboard,
        &animated_billboard,
        mover_channel,
    );
    cluster_directory.mandatory_bound = shape.mandatory_bound;
    let valid_body = || {
        valid_id50(
            &cluster_directory,
            &base,
            &direct,
            &indirect_delta,
            &direct_delta,
            &animated_direct_delta,
            mover_channel,
            id50_body,
        )
    };
    let id50 = match id50_body {
        Id50Body::Valid | Id50Body::Coded | Id50Body::CorruptFrame => valid_body(),
        Id50Body::Malformed => vec![0],
        Id50Body::OldVersion => {
            let mut bytes = valid_body();
            bytes[0..4].copy_from_slice(&(CLUSTER_SH_PAYLOADS_VERSION - 1).to_le_bytes());
            bytes
        }
    };
    let id50_metadata_len = ClusterShPayloadsSection::metadata_len_from_header(&id50).unwrap_or(0);

    let mut sections = vec![
        blob(
            SectionId::Geometry,
            GEOMETRY_CONTAINER_VERSION,
            GeometrySection {
                vertices: Vec::new(),
                indices: Vec::new(),
                faces: Vec::new(),
            }
            .to_bytes(),
        ),
        blob(SectionId::Bvh, 1, bvh.to_bytes()),
        blob(SectionId::Cells, 1, cells.to_bytes()),
        blob(SectionId::CellLocator, 1, locator.to_bytes()),
        blob(
            SectionId::DeltaShVolumes,
            1,
            indirect_delta.to_bytes_with_body(body(SectionId::DeltaShVolumes)),
        ),
        blob(
            SectionId::OctahedralShVolume,
            1,
            base.try_to_bytes_with_body(body(SectionId::OctahedralShVolume))
                .unwrap(),
        ),
        blob(
            SectionId::DirectShVolume,
            1,
            direct
                .try_to_bytes_with_body(body(SectionId::DirectShVolume))
                .unwrap(),
        ),
        blob(SectionId::AlphaLights, 1, alpha_lights.to_bytes()),
        blob(
            SectionId::EntityShadowLights,
            1,
            shadow_selection.to_bytes(),
        ),
        blob(
            SectionId::DirectShDeltaVolumes,
            1,
            direct_delta.to_bytes_with_body(body(SectionId::DirectShDeltaVolumes)),
        ),
        blob(
            SectionId::AnimatedDirectShDeltaVolumes,
            1,
            animated_direct_delta
                .try_to_bytes_with_body(body(SectionId::AnimatedDirectShDeltaVolumes))
                .unwrap(),
        ),
        blob(
            SectionId::BillboardDirectScatterVolume,
            1,
            billboard.to_bytes(),
        ),
        blob(
            SectionId::AnimatedBillboardDirectScatterDeltaVolumes,
            1,
            animated_billboard.to_bytes(),
        ),
        blob(
            SectionId::ClusterDirectory,
            shape.container_version,
            cluster_directory.try_to_bytes().unwrap(),
        ),
        blob(
            SectionId::ClusterShPayloads,
            CLUSTER_SH_PAYLOADS_CONTAINER_VERSION,
            id50,
        ),
        blob(
            SectionId::TextureCacheKeys,
            1,
            TextureCacheKeysSection::default().to_bytes(),
        ),
        blob(
            SectionId::FogVolumes,
            1,
            FogVolumesSection::default().to_bytes(),
        ),
        blob(
            SectionId::EnvironmentVolumes,
            1,
            EnvironmentVolumesSection::default().to_bytes(),
        ),
    ];
    sections.extend(extra_sections);
    crate::prl_load_test_fixtures::complete_texture_table_sections(&mut sections);

    let mut file = std::fs::File::create(&path).unwrap();
    write_prl(&mut file, &sections).unwrap();
    StreamFixture {
        _directory: directory,
        path,
        large_atlas_bytes: base.compact_atlas.len(),
        id50_metadata_len,
    }
}

/// A whole-load level with no ids 49/50 and no lighting besides `base`
/// (id 34) and `extra_sections`: the smallest PRL that loads its SH whole.
pub(crate) fn write_minimal_whole_load_fixture(
    base: &OctahedralShVolumeSection,
    extra_sections: Vec<SectionBlob>,
) -> StreamFixture {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("minimal-whole-load.prl");
    let mut sections = vec![
        blob(
            SectionId::Geometry,
            GEOMETRY_CONTAINER_VERSION,
            GeometrySection {
                vertices: Vec::new(),
                indices: Vec::new(),
                faces: Vec::new(),
            }
            .to_bytes(),
        ),
        blob(
            SectionId::Bvh,
            1,
            BvhSection {
                nodes: Vec::new(),
                leaves: Vec::new(),
                root_node_index: 0,
            }
            .to_bytes(),
        ),
        blob(SectionId::Cells, 1, fixture_cells().to_bytes()),
        blob(SectionId::CellLocator, 1, fixture_locator().to_bytes()),
        blob(SectionId::OctahedralShVolume, 1, base.to_bytes()),
        blob(
            SectionId::TextureCacheKeys,
            1,
            TextureCacheKeysSection::default().to_bytes(),
        ),
        blob(
            SectionId::FogVolumes,
            1,
            FogVolumesSection::default().to_bytes(),
        ),
        blob(
            SectionId::EnvironmentVolumes,
            1,
            EnvironmentVolumesSection::default().to_bytes(),
        ),
    ];
    sections.extend(extra_sections);
    crate::prl_load_test_fixtures::complete_texture_table_sections(&mut sections);
    let mut file = std::fs::File::create(&path).unwrap();
    write_prl(&mut file, &sections).unwrap();
    StreamFixture {
        _directory: directory,
        path,
        large_atlas_bytes: base.compact_atlas.len(),
        id50_metadata_len: 0,
    }
}

fn blob(section_id: SectionId, version: u16, data: Vec<u8>) -> SectionBlob {
    SectionBlob {
        section_id: section_id as u32,
        version,
        data,
    }
}

fn fixture_cells() -> CellsSection {
    CellsSection {
        cells: vec![
            CellRecord {
                bounds_min: [0.0, 0.0, 0.0],
                bounds_max: [16.0, 16.0, 4.0],
                flags: 0,
                face_start: 0,
                face_count: 0,
                portal_ref_start: 0,
                portal_ref_count: 0,
            },
            CellRecord {
                bounds_min: [20.0, 0.0, 0.0],
                bounds_max: [21.0, 1.0, 1.0],
                flags: 0,
                face_start: 0,
                face_count: 0,
                portal_ref_start: 0,
                portal_ref_count: 0,
            },
        ],
        portal_refs: Vec::new(),
    }
}

fn fixture_locator() -> CellLocatorSection {
    CellLocatorSection {
        root: CellLocatorChild::Node(0),
        nodes: vec![CellLocatorNodeRecord {
            plane_normal: [1.0, 0.0, 0.0],
            plane_distance: 17.0,
            front: CellLocatorChild::Cell(1),
            back: CellLocatorChild::Cell(0),
        }],
    }
}

fn fixture_alpha_lights() -> AlphaLightsSection {
    AlphaLightsSection {
        lights: vec![AlphaLightRecord {
            origin: [0.0, 0.0, 0.0],
            light_type: AlphaLightType::Point,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: AlphaFalloffModel::Linear,
            falloff_range: 8.0,
            cone_angle_inner: 0.0,
            cone_angle_outer: 0.0,
            cone_direction: [0.0, 0.0, 0.0],
            is_dynamic: false,
            casts_entity_shadows: false,
            leaf_index: ALPHA_LIGHT_LEAF_UNASSIGNED,
            shadow_type: AlphaShadowType::StaticLightMap,
        }],
    }
}

fn large_base_section() -> OctahedralShVolumeSection {
    base_section_with_grid(GRID_DIMENSIONS)
}

/// A whole id 34 over `grid`: every probe valid at L0 with E[d] 1 and
/// E[d²] 2, one stored tile each.
pub(crate) fn base_section_with_grid(grid: [u32; 3]) -> OctahedralShVolumeSection {
    let probe_count = grid[0] * grid[1] * grid[2];
    let layout =
        irradiance_atlas_array_layout([probe_count, 1, 1], 6, MAX_SH_ATLAS_DIMENSION).unwrap();
    let atlas_len = layout.layer_count as usize
        * layout.atlas_width as usize
        * layout.atlas_height as usize
        * 8;
    OctahedralShVolumeSection {
        grid_origin: [0.5, 0.5, 0.5],
        cell_size: [1.0, 1.0, 1.0],
        grid_dimensions: grid,
        probe_stride: OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension: 6,
        tile_border: 1,
        atlas_dimensions: [layout.atlas_width, layout.atlas_height],
        layer_count: layout.layer_count,
        tiles_per_layer: layout.tiles_per_layer,
        atlas_tiles_per_row: layout.atlas_tiles_per_row,
        probes: vec![
            OctahedralShProbe {
                validity: 1,
                mean_distance: 0x3c00,
                mean_sq_distance: 0x4000,
                density_level: 0,
                node_scale: 0,
            };
            probe_count as usize
        ],
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        compact_atlas: vec![0xa5; atlas_len],
        animation_descriptors: vec![AnimationDescriptor::default()],
        slot_for_map_light: Vec::new(),
    }
}

fn direct_section(base: &OctahedralShVolumeSection) -> DirectShVolumeSection {
    DirectShVolumeSection {
        grid_origin: base.grid_origin,
        cell_size: base.cell_size,
        grid_dimensions: base.grid_dimensions,
        tile_dimension: base.tile_dimension,
        tile_border: base.tile_border,
        atlas_dimensions: base.atlas_dimensions,
        layer_count: base.layer_count,
        tiles_per_layer: base.tiles_per_layer,
        atlas_tiles_per_row: base.atlas_tiles_per_row,
        irradiance_format: base.irradiance_format,
        atlas: vec![0x5a; base.compact_atlas.len()],
    }
}

fn indirect_delta_section() -> DeltaShVolumesSection {
    DeltaShVolumesSection {
        affinity_factor: AFFINITY_FACTOR,
        affinity_dims: AFFINITY_DIMENSIONS,
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX; AFFINITY_COUNT as usize],
        cell_levels: vec![0; AFFINITY_COUNT as usize],
        affinity_offsets: one_entry_offsets(),
        affinity_lights: vec![0],
        delta_subblocks: vec![0; sparse_tile_f16_count()],
    }
}

fn direct_delta_section() -> DirectShDeltaVolumesSection {
    DirectShDeltaVolumesSection {
        affinity_factor: AFFINITY_FACTOR,
        affinity_dims: AFFINITY_DIMENSIONS,
        tile_dimension: 6,
        tile_border: 1,
        valid_probe_masks: vec![u64::MAX; AFFINITY_COUNT as usize],
        cell_levels: vec![0; AFFINITY_COUNT as usize],
        affinity_offsets: one_entry_offsets(),
        affinity_lights: vec![0],
        delta_subblocks: vec![0; sparse_tile_f16_count()],
    }
}

fn animated_direct_delta_section() -> AnimatedDirectShDeltaVolumesSection {
    AnimatedDirectShDeltaVolumesSection {
        affinity_factor: AFFINITY_FACTOR,
        affinity_dims: AFFINITY_DIMENSIONS,
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX; AFFINITY_COUNT as usize],
        cell_levels: vec![0; AFFINITY_COUNT as usize],
        affinity_offsets: one_entry_offsets(),
        affinity_lights: vec![0],
        delta_subblocks: vec![0; sparse_tile_f16_count()],
    }
}

fn billboard_section() -> BillboardDirectScatterVolumeSection {
    let mut scatter_rgba = Vec::with_capacity(PROBE_COUNT as usize * 4);
    for _ in 0..PROBE_COUNT {
        scatter_rgba.extend([0, 0, 0, BILLBOARD_DIRECT_SCATTER_VALIDITY_ONE_F16]);
    }
    BillboardDirectScatterVolumeSection {
        grid_origin: [0.5, 0.5, 0.5],
        cell_size: [1.0, 1.0, 1.0],
        grid_dimensions: GRID_DIMENSIONS,
        scatter_rgba,
    }
}

fn animated_billboard_section() -> AnimatedBillboardDirectScatterDeltaVolumesSection {
    AnimatedBillboardDirectScatterDeltaVolumesSection {
        animation_descriptor_indices: vec![0],
        affinity_factor: AFFINITY_FACTOR,
        affinity_dims: AFFINITY_DIMENSIONS,
        affinity_offsets: one_entry_offsets(),
        affinity_lights: vec![0],
        delta_rgba: vec![0; 64 * 4],
    }
}

#[allow(clippy::too_many_arguments)]
fn cluster_directory(
    cells: &CellsSection,
    portals: &PortalsSection,
    bvh: &BvhSection,
    locator: &CellLocatorSection,
    base: &OctahedralShVolumeSection,
    direct: &DirectShVolumeSection,
    indirect_delta: &DeltaShVolumesSection,
    shadow_selection: &EntityShadowLightsSection,
    direct_delta: &DirectShDeltaVolumesSection,
    animated_direct_delta: &AnimatedDirectShDeltaVolumesSection,
    billboard: &BillboardDirectScatterVolumeSection,
    animated_billboard: &AnimatedBillboardDirectScatterDeltaVolumesSection,
    mover_channel: Option<&MoverProbeChannelSection>,
) -> ClusterDirectorySection {
    let mut directory = ClusterDirectorySection {
        runtime_cell_count: 2,
        primitive_limit: 64,
        cell_limit: 32,
        clusters: vec![
            ClusterRecord {
                bounds_min: [0.0, 0.0, 0.0],
                bounds_max: [16.0, 16.0, 4.0],
                member_start: 0,
                member_count: 1,
                range_start: 0,
                range_count: 0,
                primitive_count: 0,
                flags: 0,
            },
            ClusterRecord {
                bounds_min: [20.0, 0.0, 0.0],
                bounds_max: [21.0, 1.0, 1.0],
                member_start: 1,
                member_count: 1,
                range_start: 0,
                range_count: 0,
                primitive_count: 0,
                flags: 0,
            },
        ],
        resources: Vec::new(),
        members: vec![0, 1],
        ranges: Vec::new(),
        seam_portal_ids: Vec::new(),
        cluster_hints: Vec::new(),
        mandatory_bound: Vec::new(),
    };
    let inputs = ClusterDirectoryValidationInputs {
        cells,
        portals,
        bvh,
        cell_locator: locator,
        sh: ClusterDirectoryShInventory {
            octahedral: Some(base),
            direct: Some(direct),
            delta: Some(indirect_delta),
            shadow_selection: Some(shadow_selection),
            direct_delta: Some(direct_delta),
            animated_direct_delta: Some(animated_direct_delta),
            billboard: Some(billboard),
            animated_billboard_delta: Some(animated_billboard),
            mover_channel,
        },
    };
    populate_canonical_resource_ranges(&mut directory, inputs).unwrap();
    directory.validate_semantics(inputs).unwrap();
    assert_eq!(
        directory.clusters[0].range_count,
        7 + u32::from(mover_channel.is_some())
    );
    assert_eq!(directory.clusters[1].range_count, 0);
    directory
}

#[expect(
    clippy::too_many_arguments,
    reason = "one argument per source section the fixture's id 50 is built against, plus how its chunk is stored"
)]
fn valid_id50(
    directory: &ClusterDirectorySection,
    base: &OctahedralShVolumeSection,
    direct: &DirectShVolumeSection,
    indirect_delta: &DeltaShVolumesSection,
    direct_delta: &DirectShDeltaVolumesSection,
    animated_direct_delta: &AnimatedDirectShDeltaVolumesSection,
    mover_channel: Option<&MoverProbeChannelSection>,
    body: Id50Body,
) -> Vec<u8> {
    let sources = source_metadata_from_sections(
        base,
        Some(direct),
        Some(indirect_delta),
        Some(direct_delta),
        Some(animated_direct_delta),
        mover_channel,
    );
    // Id 57's rows for cluster 0's covered cells, as the compiler lays them.
    let mover_block = mover_channel.map(|section| {
        let resource = directory
            .resources
            .iter()
            .position(|resource| resource.section_id == SectionId::MoverProbeChannel as u32)
            .expect("id 49 lists id 57") as u32;
        let cluster = &directory.clusters[0];
        let cells = directory.ranges[cluster.range_start as usize..]
            [..cluster.range_count as usize]
            .iter()
            .filter(|range| range.resource_index == resource)
            .flat_map(|range| range.start..range.start + range.count);
        let slices = section.cell_slices();
        let rows = section.streamed_rows_for(&slices, cells);
        (
            rows.len() as u32,
            section.encode_streamed_rows(&slices, &rows),
        )
    });
    let mover_bytes = mover_block
        .as_ref()
        .map_or(0, |(_, body)| body.len() as u64);
    let mut chunk = store_chunk(body.chunk_codec(), dense_and_sparse_chunk(mover_block));
    if let Id50Body::CorruptFrame = body {
        // The frame's last byte is its content checksum's.
        *chunk.last_mut().unwrap() ^= 0x5a;
    }
    let payload = chunk.clone();
    let section = ClusterShPayloadsSection {
        header: ClusterShPayloadsHeader {
            cluster_count: 2,
            source_count: sources.len() as u32,
            grid_dimensions: GRID_DIMENSIONS,
            affinity_dimensions: AFFINITY_DIMENSIONS,
            payload_bytes: payload.len() as u64,
        },
        sources: sources
            .iter()
            .map(|source| ClusterShPayloadsSourceRecord {
                section_id: source.section_id(),
                internal_version: source.internal_version(),
                kind: source.kind(),
            })
            .collect(),
        index: vec![
            ClusterShPayloadsIndexRecord {
                payload_offset: 0,
                payload_len: chunk.len() as u64,
                decoded_bytes: decoded_chunk_bytes() + mover_bytes,
                requested_resident_bytes: u64::from(STORED_TILES) * 2 * 8 * 8 * 8
                    + 3 * (16 + sparse_tile_f16_count() as u64 * 2)
                    + mover_bytes,
                stored_tile_count: STORED_TILES,
                dense_patch_count: PROBE_COUNT,
                affinity_patch_count: AFFINITY_COUNT * 3,
                hash: *blake3::hash(&chunk).as_bytes(),
            },
            ClusterShPayloadsIndexRecord {
                payload_offset: chunk.len() as u64,
                payload_len: 0,
                decoded_bytes: 0,
                requested_resident_bytes: 0,
                stored_tile_count: 0,
                dense_patch_count: 0,
                affinity_patch_count: 0,
                hash: *blake3::hash(&[]).as_bytes(),
            },
        ],
    };
    section
        .validate_against(ClusterShPayloadsValidationInputs {
            directory,
            base: base.into(),
            sources: &sources,
        })
        .unwrap();
    section.try_to_bytes(&payload).unwrap()
}

/// The fixture's one chunk, with id 57's row block (row count, body) last
/// when given.
fn dense_and_sparse_chunk(mover_block: Option<(u32, Vec<u8>)>) -> Vec<u8> {
    let isolated_layout = cluster_sh_isolated_atlas_array_layout(STORED_TILES).unwrap();
    let isolated_atlas_len = isolated_layout.layer_count as usize
        * isolated_layout.atlas_width as usize
        * isolated_layout.atlas_height as usize
        * 8;
    let blocks = vec![
        (
            SectionId::DeltaShVolumes,
            3,
            AFFINITY_COUNT,
            one_entry_sparse_rows(),
        ),
        (
            SectionId::OctahedralShVolume,
            0,
            PROBE_COUNT,
            probe_patches(),
        ),
        (
            SectionId::OctahedralShVolume,
            1,
            STORED_TILES,
            isolated_atlas_body(&isolated_layout, isolated_atlas_len),
        ),
        (
            SectionId::DirectShVolume,
            1,
            STORED_TILES,
            isolated_atlas_body(&isolated_layout, isolated_atlas_len),
        ),
        (
            SectionId::DirectShDeltaVolumes,
            3,
            AFFINITY_COUNT,
            one_entry_sparse_rows(),
        ),
        (
            SectionId::AnimatedDirectShDeltaVolumes,
            3,
            AFFINITY_COUNT,
            one_entry_sparse_rows(),
        ),
    ];
    let mut blocks = blocks;
    blocks.extend(mover_block.map(|(rows, body)| {
        (
            SectionId::MoverProbeChannel,
            postretro_level_format::cluster_sh_payloads::CLUSTER_SH_MOVER_ROWS_BLOCK_KIND,
            rows,
            body,
        )
    }));
    let table_len = 16 + blocks.len() * 32;
    let body_len: usize = blocks.iter().map(|(_, _, _, body)| body.len()).sum();
    let mut bytes = Vec::with_capacity(table_len + body_len);
    push_u32(&mut bytes, CLUSTER_SH_PAYLOADS_VERSION);
    push_u32(&mut bytes, 0);
    push_u32(&mut bytes, blocks.len() as u32);
    push_u32(&mut bytes, 0);
    let mut offset = table_len as u64;
    for (section_id, kind, count, body) in &blocks {
        push_u32(&mut bytes, *section_id as u32);
        push_u32(&mut bytes, *kind);
        push_u32(&mut bytes, *count);
        push_u32(&mut bytes, 0);
        push_u64(&mut bytes, offset);
        push_u64(&mut bytes, body.len() as u64);
        offset += body.len() as u64;
    }
    for (_, _, _, body) in blocks {
        bytes.extend_from_slice(&body);
    }
    bytes
}

fn decoded_chunk_bytes() -> u64 {
    let isolated_layout = cluster_sh_isolated_atlas_array_layout(STORED_TILES).unwrap();
    let isolated_atlas_body_len = 20
        + isolated_layout.layer_count as u64
            * isolated_layout.atlas_width as u64
            * isolated_layout.atlas_height as u64
            * 8;
    u64::from(PROBE_COUNT) * 16
        + 2 * isolated_atlas_body_len
        + 3 * one_entry_sparse_rows_len() as u64
}

fn probe_patches() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(PROBE_COUNT as usize * 16);
    for z in 0..GRID_DIMENSIONS[2] {
        for y in 0..GRID_DIMENSIONS[1] {
            for x in 0..GRID_DIMENSIONS[0] {
                let dense_index = x + GRID_DIMENSIONS[0] * (y + GRID_DIMENSIONS[1] * z);
                let brick = x / 4 + AFFINITY_DIMENSIONS[0] * (y / 4);
                let local = x % 4 + 4 * (y % 4) + 16 * z;
                let rank = brick * 64 + local;
                push_u32(&mut bytes, dense_index);
                push_u32(&mut bytes, 0x0000_0004 | (rank << 5));
                bytes.extend_from_slice(&0x3c00u16.to_le_bytes());
                bytes.extend_from_slice(&0x4000u16.to_le_bytes());
                push_u32(&mut bytes, 0);
            }
        }
    }
    bytes
}

fn isolated_atlas_body(
    layout: &postretro_level_format::octahedral::IrradianceAtlasArrayLayout,
    atlas_len: usize,
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(20 + atlas_len);
    push_u32(&mut bytes, IRRADIANCE_FORMAT_RGBA16F);
    push_u32(&mut bytes, STORED_TILES);
    push_u32(&mut bytes, layout.atlas_width);
    push_u32(&mut bytes, layout.atlas_height);
    push_u32(&mut bytes, layout.layer_count);
    bytes.resize(20 + atlas_len, 0);
    bytes
}

fn sparse_rows_len() -> usize {
    16 + AFFINITY_COUNT as usize * CLUSTER_SH_SPARSE_ROW_RECORD_SIZE
}

fn one_entry_sparse_rows() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(one_entry_sparse_rows_len());
    push_u32(&mut bytes, AFFINITY_COUNT);
    push_u32(&mut bytes, 1);
    push_u32(&mut bytes, sparse_tile_f16_count() as u32);
    push_u32(&mut bytes, 0);
    for row in 0..AFFINITY_COUNT {
        push_u32(&mut bytes, row);
        push_u32(&mut bytes, u32::from(row != 0));
        push_u32(&mut bytes, u32::from(row == 0));
    }
    push_u32(&mut bytes, 0);
    push_u32(&mut bytes, 0);
    push_u32(&mut bytes, sparse_tile_f16_count() as u32);
    push_u32(&mut bytes, 0);
    bytes.resize(bytes.len() + sparse_tile_f16_count() * 2, 0);
    bytes
}

fn sparse_tile_f16_count() -> usize {
    64 * 6 * 6 * 3
}

fn one_entry_offsets() -> Vec<u32> {
    let mut offsets = vec![1; AFFINITY_COUNT as usize + 1];
    offsets[0] = 0;
    offsets
}

fn one_entry_sparse_rows_len() -> usize {
    sparse_rows_len() + 16 + sparse_tile_f16_count() * 2
}

fn streamed_body_ranges(fixture: &StreamFixture) -> Vec<Range<u64>> {
    let mut file = std::fs::File::open(&fixture.path).unwrap();
    let table = read_container(&mut file).unwrap();
    let entry = |section| table.find_section(section as u32).unwrap();
    let base = entry(SectionId::OctahedralShVolume);
    let direct = entry(SectionId::DirectShVolume);
    let indirect_delta = entry(SectionId::DeltaShVolumes);
    let direct_delta = entry(SectionId::DirectShDeltaVolumes);
    let animated_direct_delta = entry(SectionId::AnimatedDirectShDeltaVolumes);
    let payloads = entry(SectionId::ClusterShPayloads);
    let header = |len: usize| len as u64;
    let base_body_start = base.offset
        + header(OctahedralShVolumeSection::HEADER_SIZE)
        + u64::from(PROBE_COUNT) * u64::from(OCTAHEDRAL_PROBE_STRIDE);
    let direct_body_start = direct.offset + header(DirectShVolumeSection::HEADER_SIZE);
    // Each affinity row has an eight-byte mask and a one-byte level. The
    // offsets are a separate (count + 1)-element table, rather than four
    // bytes per row.
    let sparse_metadata_len = u64::from(AFFINITY_COUNT) * 9 + 4 * 17;
    let indirect_delta_body_start = indirect_delta.offset
        + header(DeltaShVolumesSection::FIXED_HEADER_SIZE)
        + 4
        + sparse_metadata_len
        + 4;
    let direct_delta_body_start = direct_delta.offset
        + header(DirectShDeltaVolumesSection::FIXED_HEADER_SIZE)
        + sparse_metadata_len
        + 4;
    let animated_direct_delta_body_start = animated_direct_delta.offset
        + header(AnimatedDirectShDeltaVolumesSection::FIXED_HEADER_SIZE)
        + 4
        + sparse_metadata_len
        + 4;
    vec![
        base_body_start..base_body_start + fixture.large_atlas_bytes as u64,
        direct_body_start..direct.offset + direct.size,
        indirect_delta_body_start..indirect_delta.offset + indirect_delta.size,
        direct_delta_body_start..direct_delta.offset + direct_delta.size,
        animated_direct_delta_body_start..animated_direct_delta.offset + animated_direct_delta.size,
        payloads.offset + fixture.id50_metadata_len as u64..payloads.offset + payloads.size,
    ]
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_u64(bytes: &mut Vec<u8>, value: u64) {
    bytes.extend_from_slice(&value.to_le_bytes());
}
