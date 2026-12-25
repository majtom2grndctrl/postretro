// Digest-once contract: streamed digests equal blake3 of the bytes they stand for, and a build digests each once.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
use postretro_level_format::animated_light_weight_maps::{
    AnimatedLightWeightMapsSection, TexelLight, TexelLightEntry,
};
use postretro_level_format::cell_locator::CellLocatorSection;
use postretro_level_format::cells::CellsSection;
use postretro_level_format::delta_sh_volumes::DeltaShVolumesSection;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::lightmap::{LightmapBlock, LightmapSection};
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::probe_depth_tiles::ProbeDepthTilesSection;
use postretro_level_format::sh_volume::OctahedralShVolumeSection;
use postretro_level_format::teleporters::TeleportersSection;
use postretro_level_format::{SectionId, read_container, read_section_data};
use serde::Serialize;

use super::test_fixtures::{REFLECTION_PROBE_LIGHTS, compile_map, mover_light_gate_map};
use super::*;
use crate::bake_counters::BakeCounts;

fn blake3_of(bytes: &[u8]) -> Digest {
    Digest(*blake3::hash(bytes).as_bytes())
}

fn digest_of<T: Digestible>(value: &T) -> Digest {
    Digested::new(value).digest().expect("the section digests")
}

/// Compile the reflection-probe fixture in process to `<root>/<name>.prl`,
/// warm over `<root>/cache` when `cached`. Returns the PRL path and what the
/// build spent.
fn compile(root: &Path, name: &str, cached: bool) -> (PathBuf, BakeCounts) {
    let build = compile_map(root, name, REFLECTION_PROBE_LIGHTS, cached, "0.25");
    (build.prl, build.counts)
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
    let id = SectionId::AnimatedLightChunks;
    assert_digest_is_blake3_of_wire(
        id,
        bytes(id),
        AnimatedLightChunksSection::from_bytes(bytes(id)).unwrap(),
        AnimatedLightChunksSection::to_bytes,
    );
    let id = SectionId::Portals;
    assert_digest_is_blake3_of_wire(
        id,
        bytes(id),
        PortalsSection::from_bytes(bytes(id)).unwrap(),
        PortalsSection::to_bytes,
    );
    let cells = CellsSection::from_bytes(bytes(SectionId::Cells)).unwrap();
    let id = SectionId::CellLocator;
    assert_digest_is_blake3_of_wire(
        id,
        bytes(id),
        CellLocatorSection::from_bytes(bytes(id), cells.cells.len() as u32).unwrap(),
        CellLocatorSection::to_bytes,
    );
    let id = SectionId::Teleporters;
    let teleporters = match sections.get(&(id as u32)) {
        Some(wire) => {
            let section = TeleportersSection::from_bytes(wire).unwrap();
            assert_eq!(
                &section.to_bytes(),
                wire,
                "{id:?} re-encodes to its wire bytes"
            );
            section
        }
        None => TeleportersSection::default(),
    };
    assert_eq!(digest_of(&teleporters), blake3_of(&teleporters.to_bytes()));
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
        digests.normals,
        postcard(&vertices.iter().map(|v| v.normal_oct).collect::<Vec<_>>())
    );
    assert_eq!(
        digests.tangents,
        postcard(
            &vertices
                .iter()
                .map(|v| v.tangent_packed)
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
    let faces = &geometry.geometry.faces;
    assert_eq!(
        digests.face_cells,
        postcard(&faces.iter().map(|f| f.leaf_index).collect::<Vec<_>>())
    );
    assert_eq!(
        digests.face_textures,
        postcard(&faces.iter().map(|f| f.texture_index).collect::<Vec<_>>())
    );
    assert_eq!(digests.texture_names, postcard(&geometry.texture_names));
    assert_eq!(digests.face_ranges, postcard(&geometry.face_index_ranges));
    assert!(!geometry.face_ids.is_empty());
    assert_eq!(
        digests.face_geometry_ids,
        postcard(
            &geometry
                .face_ids
                .iter()
                .map(|id| id.geometry)
                .collect::<Vec<_>>()
        )
    );
    assert_eq!(
        digests.face_variants,
        postcard(
            &geometry
                .face_ids
                .iter()
                .map(|id| id.variant)
                .collect::<Vec<_>>()
        )
    );
    // The surface alone is the same two components.
    let surface = SurfaceDigests::of(&geometry, GeometryState::PreCut).unwrap();
    assert_eq!(surface.positions, digests.positions);
    assert_eq!(surface.indices, digests.indices);
    assert_eq!(
        (surface.see_through, digests.see_through),
        (None, None),
        "an opaque map folds no see-through component"
    );
}

/// Flag face `face` of an opaque geometry as a see-through brush's.
fn flag_face(geometry: &mut crate::geometry::GeometryResult, face: usize) {
    assert!(geometry.see_through.is_empty());
    geometry.see_through = vec![false; geometry.face_index_ranges.len()];
    geometry.see_through[face] = true;
}

// With every vertex, index and range held still, the class alone changes what
// light a face blocks: every view a bake key reads misses, and tells which
// face flipped. A map with no see-through face folds as it did before.
#[test]
fn a_flipped_class_misses_every_view_of_unchanged_geometry() {
    let opaque = crate::fixture_pipeline::load_fixture("test_animated_weight_maps_mixed").geometry;
    assert!(opaque.see_through.is_empty(), "the fixture is opaque");
    let views = |geometry: &crate::geometry::GeometryResult| {
        let digests = GeometryDigests::of(geometry, GeometryState::PreAtlas).unwrap();
        let surface = SurfaceDigests::of(geometry, GeometryState::PreCut).unwrap();
        assert_eq!(surface.see_through, digests.see_through);
        [
            digests.whole(),
            digests.stable_faces.unwrap(),
            digests.see_through.unwrap_or(digests.positions),
        ]
    };
    let (mut first, mut second) = (opaque.clone(), opaque.clone());
    flag_face(&mut first, 0);
    flag_face(&mut second, 1);
    let [opaque, first, second] = [&opaque, &first, &second].map(views);
    for view in 0..opaque.len() {
        assert_ne!(opaque[view], first[view], "view {view}");
        assert_ne!(opaque[view], second[view], "view {view}");
        assert_ne!(first[view], second[view], "view {view}");
    }
}

// The mover world key's stable-faces view keys content, not numbering: a
// face reorder keeps it, a moved corner misses it, and only the pre-atlas
// state takes it.
#[test]
fn stable_faces_keep_a_face_reorder_and_miss_a_moved_corner() {
    let base = crate::fixture_pipeline::load_fixture("test_animated_weight_maps_mixed").geometry;
    assert!(!base.face_ids.is_empty(), "the fixture carries stable ids");
    let stable = |geometry: &crate::geometry::GeometryResult| {
        GeometryDigests::of(geometry, GeometryState::PreAtlas)
            .unwrap()
            .stable_faces
            .expect("the pre-atlas state takes the stable faces")
    };
    let reference = stable(&base);

    let mut reordered = base.clone();
    let last = reordered.face_index_ranges.len() - 1;
    assert!(last > 0, "the fixture has faces to reorder");
    reordered.face_index_ranges.swap(0, last);
    reordered.geometry.faces.swap(0, last);
    reordered.face_ids.swap(0, last);
    assert_eq!(stable(&reordered), reference, "a face reorder keeps it");

    let mut moved = base.clone();
    let corner = moved.geometry.indices[0] as usize;
    moved.geometry.vertices[corner].position[1] += 0.5;
    assert_ne!(stable(&moved), reference, "a moved corner misses it");

    let stamped = GeometryDigests::of(&base, GeometryState::Stamped).unwrap();
    assert!(stamped.stable_faces.is_none());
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
    let edits: [(&str, Edit); 16] = [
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
        ("face variant", |g| g.face_ids[0].variant ^= 1),
        ("face geometry id", |g| g.face_ids[0].geometry ^= 1),
        ("see-through face", |g| flag_face(g, 0)),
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

/// Every subject, by slot: a new subject fails to build until it joins.
fn every_subject() -> Vec<DigestSubject> {
    let every: Vec<DigestSubject> = (0..DigestSubject::COUNT)
        .map(|slot| {
            [
                DigestSubject::Lightmap,
                DigestSubject::AnimatedLightWeightMaps,
                DigestSubject::AnimatedLightChunks,
                DigestSubject::PlacedAnimatedLightChunks,
                DigestSubject::DeltaShVolumes,
                DigestSubject::OctahedralShVolume,
                DigestSubject::EnvironmentVolumes,
                DigestSubject::ProbeDepthTiles,
                DigestSubject::Portals,
                DigestSubject::CellLocator,
                DigestSubject::Teleporters,
                DigestSubject::Geometry(GeometryState::PreAtlas),
                DigestSubject::Geometry(GeometryState::Prepared),
                DigestSubject::Geometry(GeometryState::PreCut),
                DigestSubject::Geometry(GeometryState::Stamped),
                DigestSubject::PreAnalysisShVolume,
                DigestSubject::PreAnalysisDirectShVolume,
                DigestSubject::PreAnalysisDeltaShVolumes,
                DigestSubject::PreAnalysisEntityShadowLights,
                DigestSubject::PreAnalysisDirectShDeltaVolumes,
                DigestSubject::PreAnalysisAnimatedDirectShDeltaVolumes,
                DigestSubject::ProvisionalMoverProbeChannel,
            ][slot]
        })
        .collect();
    for (slot, subject) in every.iter().enumerate() {
        assert_eq!(subject.slot(), slot, "{subject:?}");
    }
    every
}

/// Each subject a cached build of `map` digests: exactly once, cold or warm,
/// for each in `read`, never for the rest; an uncached build none.
fn assert_digested_once(map: &str, read: &[DigestSubject]) {
    let root = tempfile::tempdir().unwrap();
    for run in ["cold", "warm"] {
        let counts = compile_map(root.path(), run, map, true, "0.25").counts;
        let taken: Vec<_> = every_subject()
            .into_iter()
            .map(|subject| (subject, counts.digests.of(subject)))
            .collect();
        for &(subject, count) in &taken {
            let expected = u32::from(read.contains(&subject));
            assert_eq!(
                count, expected,
                "{run}: {subject:?}; every count: {taken:?}"
            );
        }
    }
    let counts = compile_map(root.path(), "uncached", map, false, "0.25").counts;
    for subject in every_subject() {
        assert_eq!(counts.digests.of(subject), 0, "uncached: {subject:?}");
    }
}

// AC Y1: a cached build digests each section its keys read and each geometry
// state a key reads exactly once, whether the stages miss or hit; an
// uncached build digests nothing. The reflection-probe fixture reads every
// state but the pre-cut copy (no face is cut). The probe entries key the
// lightmap, weight maps, SH, delta and depth-tile sections per block, cell
// and lattice probe their hit faces read, never whole, so no key digests
// those; nor the shipped id 24, which only the mover gate's animated tier
// reads. The SH analysis memo's key digests the span's inputs, all but id 57
// (no mover).
#[test]
fn a_build_digests_each_section_and_geometry_state_once() {
    use DigestSubject::*;
    assert_digested_once(
        REFLECTION_PROBE_LIGHTS,
        &[
            PlacedAnimatedLightChunks,
            EnvironmentVolumes,
            Portals,
            CellLocator,
            Teleporters,
            Geometry(GeometryState::PreAtlas),
            Geometry(GeometryState::Prepared),
            Geometry(GeometryState::Stamped),
            PreAnalysisShVolume,
            PreAnalysisDirectShVolume,
            PreAnalysisDeltaShVolumes,
            PreAnalysisEntityShadowLights,
            PreAnalysisDirectShDeltaVolumes,
            PreAnalysisAnimatedDirectShDeltaVolumes,
        ],
    );
}

// AC Y1: with movers, the gate's animated tier reads the shipped ids 24 and
// 25, each digested once beside the placed chunks the weight maps read. The
// fixture places no reflection probe and has no usable portal, so the keys
// over the other sections never run and nothing digests those, the stamped
// geometry, which only the reflection-probe keys read, among them.
#[test]
fn a_mover_build_digests_the_shipped_animated_sections_once() {
    use DigestSubject::*;
    assert_digested_once(
        &mover_light_gate_map(),
        &[
            AnimatedLightWeightMaps,
            AnimatedLightChunks,
            PlacedAnimatedLightChunks,
            Geometry(GeometryState::PreAtlas),
            Geometry(GeometryState::Prepared),
            PreAnalysisShVolume,
            PreAnalysisDirectShVolume,
            PreAnalysisDeltaShVolumes,
            PreAnalysisEntityShadowLights,
            PreAnalysisDirectShDeltaVolumes,
            PreAnalysisAnimatedDirectShDeltaVolumes,
            ProvisionalMoverProbeChannel,
        ],
    );
}
