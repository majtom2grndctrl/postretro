// Digest-once contract: streamed digests equal blake3 of the bytes they stand for, and a build digests each once.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use postretro_level_format::animated_light_weight_maps::{
    AnimatedLightWeightMapsSection, TexelLight, TexelLightEntry,
};
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::lightmap::{LightmapBlock, LightmapSection};
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_level_format::{SectionId, read_container, read_section_data};
use serde::Serialize;

use super::*;
use crate::bake_counters::{BakeCounts, counted};

/// A sealed hall with a pool under animated lights: it places a reflection
/// probe and ships ids 22, 25, 27, 34, 52 and 59.
const FIXTURE: &str = include_str!("../../tests/fixtures/reflection_probe_lights.map");

fn blake3_of(bytes: &[u8]) -> Digest {
    Digest(*blake3::hash(bytes).as_bytes())
}

fn digest_of<T: Digestible>(value: &T) -> Digest {
    Digested::new(value).digest().expect("the section digests")
}

/// Compile [`FIXTURE`] in process to `<root>/<name>.prl`, warm over
/// `<root>/cache` when `cached`, with SH bodies kept so ids 27 and 34 decode
/// whole. Returns the PRL path and what the build spent.
fn compile(root: &Path, name: &str, cached: bool) -> (PathBuf, BakeCounts) {
    let map = root.join("maps/reflection_probe_lights.map");
    std::fs::create_dir_all(map.parent().unwrap()).unwrap();
    std::fs::write(&map, FIXTURE).unwrap();
    let out = root.join(format!("{name}.prl"));
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut argv = vec![
        path(&map),
        "-o".to_owned(),
        path(&out),
        "--baked-root".to_owned(),
        path(&root.join("baked")),
        "--whole-load-sh".to_owned(),
        "--lightmap-density".to_owned(),
        "0.25".to_owned(),
    ];
    if cached {
        argv.extend(["--cache-dir".to_owned(), path(&root.join("cache"))]);
    } else {
        argv.push("--no-cache".to_owned());
    }
    let args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    let cache = crate::construct_stage_cache(&args);
    let ((), counts) = counted(2, || {
        crate::pipeline::lightmap_stage::with_reach_verify(false, || {
            crate::pipeline::run(
                &args,
                cache,
                Instant::now(),
                Arc::new(crate::reporter::PlainReporter::new(
                    Instant::now(),
                    crate::logger::LogSink::default(),
                )),
                Arc::new(crate::governor::Governor::new(2, false)),
            )
        })
        .expect("the fixture compiles")
    });
    (out, counts)
}

fn sections(prl: &Path) -> BTreeMap<u32, Vec<u8>> {
    let mut cursor = Cursor::new(std::fs::read(prl).unwrap());
    let meta = read_container(&mut cursor).unwrap();
    let ids: Vec<u32> = meta.sections.iter().map(|entry| entry.section_id).collect();
    ids.into_iter()
        .map(|id| {
            let bytes = read_section_data(&mut cursor, &meta, id).unwrap().unwrap();
            (id, bytes)
        })
        .collect()
}

/// `section`, decoded from its wire bytes `bytes`, re-encodes to them, and
/// its streamed digest is blake3 of them.
fn assert_digest_is_blake3_of_wire<T: Digestible>(
    id: SectionId,
    bytes: &[u8],
    section: T,
    to_bytes: impl Fn(&T) -> Vec<u8>,
) {
    assert!(!bytes.is_empty(), "{id:?} is written");
    assert_eq!(
        to_bytes(&section),
        bytes,
        "{id:?} re-encodes to its wire bytes"
    );
    assert_eq!(digest_of(&section), blake3_of(bytes), "{id:?}");
}

// Every section the reflection-probe key reads, from a compiled fixture: the
// streamed digest is blake3 of the section's wire bytes.
#[test]
fn compiled_sections_digest_as_blake3_of_their_wire_bytes() {
    let root = tempfile::tempdir().unwrap();
    let (prl, _) = compile(root.path(), "cold", false);
    let sections = sections(&prl);
    let bytes = |id: SectionId| {
        sections
            .get(&(id as u32))
            .unwrap_or_else(|| panic!("{id:?} is written; present: {:?}", sections.keys()))
            .as_slice()
    };

    let id = SectionId::Lightmap;
    assert_digest_is_blake3_of_wire(
        id,
        bytes(id),
        LightmapSection::from_bytes(bytes(id)).unwrap(),
        LightmapSection::to_bytes,
    );
    let id = SectionId::AnimatedLightWeightMaps;
    assert_digest_is_blake3_of_wire(
        id,
        bytes(id),
        AnimatedLightWeightMapsSection::from_bytes(bytes(id)).unwrap(),
        AnimatedLightWeightMapsSection::to_bytes,
    );
    let id = SectionId::DeltaShVolumes;
    assert_digest_is_blake3_of_wire(
        id,
        bytes(id),
        DeltaShVolumesSection::from_bytes(bytes(id)).unwrap(),
        DeltaShVolumesSection::to_bytes,
    );
    let id = SectionId::OctahedralShVolume;
    assert_digest_is_blake3_of_wire(
        id,
        bytes(id),
        OctahedralShVolumeSection::from_bytes(bytes(id)).unwrap(),
        |section| section.try_to_bytes().unwrap(),
    );
    let id = SectionId::EnvironmentVolumes;
    assert_digest_is_blake3_of_wire(
        id,
        bytes(id),
        EnvironmentVolumesSection::from_bytes(bytes(id)).unwrap(),
        EnvironmentVolumesSection::to_bytes,
    );
    let id = SectionId::ProbeDepthTiles;
    if let Some(wire) = sections.get(&(id as u32)) {
        assert_digest_is_blake3_of_wire(
            id,
            wire,
            ProbeDepthTilesSection::from_bytes(wire).unwrap(),
            ProbeDepthTilesSection::to_bytes,
        );
    }
    let tiles = ProbeDepthTilesSection::default();
    assert_eq!(digest_of(&tiles), blake3_of(&tiles.to_bytes()));

    // An absent section digests as no bytes, as the key's empty fold did.
    assert_eq!(
        digest_of(&None::<DeltaShVolumesSection>),
        blake3_of(&[]),
        "absent"
    );
}

// Sections past the writer's chunk, one write past it whole and many small
// ones across chunk boundaries, still digest as blake3 of their bytes.
#[test]
fn sections_larger_than_a_chunk_digest_as_blake3_of_their_bytes() {
    let block = |len: usize| LightmapBlock {
        codec: postretro_level_format::coded_plane::BlockCodec::Raw,
        cell_id: 0,
        width: 1,
        height: 1,
        irradiance: (0..len).map(|i| (i * 7) as u8).collect(),
        direction: vec![3; 5],
    };
    let lightmap = LightmapSection {
        direction_texel_scale: 1,
        irradiance_format: postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F,
        mode: postretro_level_format::lightmap::LightmapMode::Shadowed,
        blocks: vec![
            block(100),
            block(3 * CHUNK_BYTES + 17),
            block(CHUNK_BYTES / 8),
        ],
    };
    assert_eq!(digest_of(&lightmap), blake3_of(&lightmap.to_bytes()));

    let lights = 3 * CHUNK_BYTES / 12 + 5;
    let maps = AnimatedLightWeightMapsSection {
        offset_counts: vec![
            TexelLightEntry {
                offset: 0,
                count: lights as u32,
            };
            9
        ],
        texel_lights: (0..lights)
            .map(|i| TexelLight {
                light_index: i as u32,
                weight: i as f32 * 0.5,
                direction_oct: [i as u16, !(i as u16)],
            })
            .collect(),
        ..AnimatedLightWeightMapsSection::empty()
    };
    assert_eq!(digest_of(&maps), blake3_of(&maps.to_bytes()));
}

// Each geometry component is blake3 of the postcard bytes of the `Vec` it
// stands for, on a compiled fixture's geometry.
#[test]
fn geometry_components_digest_as_blake3_of_their_postcard_bytes() {
    let geometry =
        crate::fixture_pipeline::load_fixture("test_animated_weight_maps_mixed").geometry;
    let digests = GeometryDigests::of(&geometry, GeometryState::Stamped).unwrap();
    fn postcard(value: &impl Serialize) -> Digest {
        blake3_of(&::postcard::to_allocvec(value).unwrap())
    }
    let vertices = &geometry.geometry.vertices;
    assert!(!vertices.is_empty());
    assert_eq!(
        digests.positions,
        postcard(&vertices.iter().map(|v| v.position).collect::<Vec<_>>())
    );
    assert_eq!(
        digests.normals_and_tangents,
        postcard(
            &vertices
                .iter()
                .map(|v| (v.normal_oct, v.tangent_packed))
                .collect::<Vec<_>>()
        )
    );
    assert_eq!(
        digests.uvs,
        postcard(&vertices.iter().map(|v| v.uv).collect::<Vec<_>>())
    );
    assert_eq!(
        digests.lightmap_uvs_and_blocks,
        postcard(
            &vertices
                .iter()
                .map(|v| (v.lightmap_uv, v.lightmap_block, v.animated_block))
                .collect::<Vec<_>>()
        )
    );
    assert_eq!(digests.indices, postcard(&geometry.geometry.indices));
    assert_eq!(digests.faces, postcard(&geometry.geometry.faces));
    assert_eq!(digests.texture_names, postcard(&geometry.texture_names));
    assert_eq!(digests.face_ranges, postcard(&geometry.face_index_ranges));
    assert_eq!(digests.face_ids, postcard(&geometry.face_ids));
}

// The whole digest moves with every byte `postcard(geometry)` holds: one
// edit per component, each vertex field its own.
#[test]
fn whole_geometry_digest_misses_on_any_component_edit() {
    let base = crate::fixture_pipeline::load_fixture("test_animated_weight_maps_mixed").geometry;
    let whole = |geometry: &crate::geometry::GeometryResult| {
        GeometryDigests::of(geometry, GeometryState::Stamped)
            .unwrap()
            .whole()
    };
    let reference = whole(&base);
    assert_eq!(reference, whole(&base.clone()), "an unchanged copy hits");
    type Edit = fn(&mut crate::geometry::GeometryResult);
    let edits: [(&str, Edit); 14] = [
        ("position", |g| g.geometry.vertices[0].position[1] += 0.5),
        ("uv", |g| g.geometry.vertices[0].uv[0] += 0.5),
        ("normal", |g| g.geometry.vertices[0].normal_oct[0] ^= 1),
        ("tangent", |g| g.geometry.vertices[0].tangent_packed[1] ^= 1),
        ("lightmap uv", |g| {
            g.geometry.vertices[0].lightmap_uv[0] ^= 1
        }),
        ("lightmap block", |g| {
            g.geometry.vertices[0].lightmap_block ^= 1
        }),
        ("animated block", |g| {
            g.geometry.vertices[0].animated_block ^= 1
        }),
        ("indices", |g| g.geometry.indices.swap(0, 1)),
        ("face cell", |g| g.geometry.faces[0].leaf_index ^= 1),
        ("face texture", |g| g.geometry.faces[0].texture_index ^= 1),
        ("texture names", |g| g.texture_names.names.push("x".into())),
        ("face ranges", |g| g.face_index_ranges[0].index_count ^= 1),
        ("face ids", |g| g.face_ids[0].variant ^= 1),
        ("vertex count", |g| {
            let last = g.geometry.vertices.last().unwrap().clone();
            g.geometry.vertices.push(last);
        }),
    ];
    for (what, edit) in edits {
        let mut edited = base.clone();
        edit(&mut edited);
        assert_ne!(reference, whole(&edited), "{what}");
    }
}

// A cached build digests each section the reflection-probe key reads, and
// the stamped geometry, exactly once, whether the stage misses or hits; an
// uncached build digests nothing.
#[test]
fn a_build_digests_each_section_and_geometry_state_once() {
    let root = tempfile::tempdir().unwrap();
    let every = [
        DigestSubject::Lightmap,
        DigestSubject::AnimatedLightWeightMaps,
        DigestSubject::DeltaShVolumes,
        DigestSubject::OctahedralShVolume,
        DigestSubject::EnvironmentVolumes,
        DigestSubject::ProbeDepthTiles,
        DigestSubject::Geometry(GeometryState::Stamped),
    ];
    assert_eq!(every.len(), DigestSubject::COUNT);
    for run in ["cold", "warm"] {
        let (_, counts) = compile(root.path(), run, true);
        for subject in every {
            assert_eq!(counts.digests.of(subject), 1, "{run}: {subject:?}");
        }
    }
    let (_, counts) = compile(root.path(), "uncached", false);
    for subject in every {
        assert_eq!(counts.digests.of(subject), 0, "uncached: {subject:?}");
    }
}
