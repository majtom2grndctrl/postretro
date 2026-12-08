// Reflection-probe identity key: what fixes one probe's primary rays and what they hit, by stable identity.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Stable identity, Reflection-probe locality)

use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_LIGHTS_PER_PROBE, REFLECTION_PROBE_TILE_BORDER,
};

use super::fold::{Fold, stable_faces};
use crate::brush_identity::StableSideId;
use crate::cache::CacheKey;
use crate::geometry::{GeometryResult, StableFaceId};
use crate::map_data::{BrushVolume, TextureProjection};
use crate::reflection_probes::capture::SUPERSAMPLE_OFFSETS;
use crate::reflection_probes::capture_brushes::CaptureBrushes;
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::exclusion::{ExclusionConstants, ScreenSpaceLayers, classifies};
use crate::reflection_probes::placement::PlacedProbe;
use crate::reflection_probes::reference::REFERENCE_MEAN_SAMPLES;
use crate::reflection_probes::sh_sample::PRODUCTION_PROBE_OCCLUSION;
use crate::reflection_probes::shading::PRODUCTION_INDIRECT_WEIGHT;
use crate::reflection_probes::tile::ProbeTile;
use crate::reflection_probes::{STAGE_ID, STAGE_VERSION};

/// The build-wide part of every probe's identity key, folded once, and what
/// each probe's own part reads.
pub(in crate::reflection_probes) struct IdentityScene<'a> {
    prefix: [u8; 32],
    floor_constants: [u8; 4],
    geometry: &'a GeometryResult,
    brushes: CaptureBrushes<'a>,
}

impl<'a> IdentityScene<'a> {
    /// `max_distance` is the capture's ray length, a function of the map
    /// bounds the geometry digest already fixes, folded for clarity.
    /// `tracer_epoch` is `ray_traversal::TRACER_EPOCH`: primary and shadow
    /// rays trace.
    pub(in crate::reflection_probes) fn new(
        geometry: &'a GeometryResult,
        brushes: CaptureBrushes<'a>,
        constants: &ExclusionConstants,
        glossy_reflections: bool,
        tile: ProbeTile,
        max_distance: f32,
        tracer_epoch: u32,
    ) -> Self {
        let mut fold = Fold::new("reflection probe identity");
        fold.u32(tracer_epoch);
        for value in [
            tile.dimension(),
            REFLECTION_PROBE_TILE_BORDER,
            u32::from(PRODUCTION_PROBE_OCCLUSION),
            REFERENCE_MEAN_SAMPLES,
            REFLECTION_PROBE_LIGHTS_PER_PROBE as u32,
        ] {
            fold.u32(value);
        }
        for value in SUPERSAMPLE_OFFSETS.iter().flatten() {
            fold.f32(*value);
        }
        fold.f32(PRODUCTION_INDIRECT_WEIGHT);
        fold.f32(max_distance);
        // The gate itself: toggling it re-captures even a probe whose
        // placement it leaves unchanged.
        fold.u8(u8::from(glossy_reflections));
        fold.bytes(&constants.key_bytes());
        fold.digest(&stable_geometry(geometry));
        Self {
            prefix: fold.finish(),
            floor_constants: constants.floor_key_bytes(),
            geometry,
            brushes,
        }
    }

    /// The geometry the keys read.
    pub(in crate::reflection_probes) fn geometry(&self) -> &'a GeometryResult {
        self.geometry
    }

    /// `probe`'s identity key under its `exclusion`. It folds no global
    /// entity, face, brush or light index and no id-52 piece: placement
    /// enters as its output, faces and brushes by stable identity.
    pub(in crate::reflection_probes) fn key(
        &self,
        probe: &PlacedProbe,
        exclusion: &ProbeExclusion<'_>,
    ) -> CacheKey {
        let mut fold = Fold::new("reflection probe identity, one probe");
        fold.digest(&self.prefix);
        for value in probe
            .capture_point
            .iter()
            .chain(&probe.box_min)
            .chain(&probe.box_max)
        {
            fold.f32(*value);
        }
        for value in probe.facing.normal().to_array() {
            fold.f64(value);
        }
        // The floor layer's stride keys a glossy floor's thin rule, only for
        // a probe that reads it.
        if classifies(probe) && ScreenSpaceLayers::of(probe).reads_floor_stride() {
            fold.bytes(&self.floor_constants);
        }
        fold.faces(&stable_faces(self.geometry, &probe.world_faces));
        fold.faces(&stable_faces(self.geometry, exclusion.transparent_faces()));
        self.fold_exclusion(&mut fold, exclusion);
        CacheKey::new(STAGE_ID, STAGE_VERSION, &fold.finish())
    }

    /// The excluded brushes in stable order, each with its post-cut faces,
    /// hull planes and contacts; then every kept contact candidate in stable
    /// order with its faces, planes and sides (a fill's covering test,
    /// material and projection). CSG hides what an excluded hull buries, so
    /// the geometry alone does not tell a flush pillar from a sunk one.
    fn fold_exclusion(&self, fold: &mut Fold, exclusion: &ProbeExclusion<'_>) {
        let ids = self.brushes.ids;
        let stable = |brushes: &[u32]| {
            let mut out: Vec<_> = brushes.iter().map(|&b| ids[b as usize]).collect();
            out.sort_unstable();
            out
        };
        let mut excluded: Vec<(usize, u32)> =
            exclusion.excluded().iter().copied().enumerate().collect();
        excluded.sort_unstable_by_key(|&(_, brush)| ids[brush as usize]);
        fold.u64(excluded.len() as u64);
        for (slot, brush) in excluded {
            fold.u128(ids[brush as usize].0);
            fold.faces(&stable_faces(self.geometry, exclusion.faces_of(slot)));
            hull_planes(fold, &self.brushes.volumes[brush as usize]);
            let (kept, others) = exclusion.contacts_of(slot);
            for set in [stable(&kept), stable(&others)] {
                fold.u64(set.len() as u64);
                for id in set {
                    fold.u128(id.0);
                }
            }
        }
        let mut kept: Vec<u32> = exclusion.kept_contacts().collect();
        kept.sort_unstable_by_key(|&brush| ids[brush as usize]);
        fold.u64(kept.len() as u64);
        for brush in kept {
            fold.u128(ids[brush as usize].0);
            fold.faces(&stable_faces(self.geometry, exclusion.brush_faces(brush)));
            let volume = &self.brushes.volumes[brush as usize];
            hull_planes(fold, volume);
            hull_sides(fold, volume);
        }
    }
}

/// The static geometry the capture traces and shades, in stable-face order:
/// each face's id, its triangles' corners in canonical order with their
/// normals and texture UVs, and its texture's name. Global indices into
/// other sections (lightmap and animated blocks) stay out, as do lightmap
/// UVs: the derived inputs fold what those name, per hit face. Whole map for
/// now: an edit anywhere re-keys every probe.
fn stable_geometry(geometry: &GeometryResult) -> [u8; 32] {
    let section = &geometry.geometry;
    let mut faces: Vec<(StableFaceId, usize)> = (0..geometry.face_index_ranges.len())
        .map(|face| (geometry.face_id(face), face))
        .collect();
    faces.sort_unstable();
    let mut fold = Fold::new("reflection probe stable geometry");
    fold.u64(faces.len() as u64);
    for (id, face) in faces {
        fold.faces(&[id]);
        let range = geometry.face_index_ranges[face];
        let first = range.index_offset as usize;
        let indices = &section.indices[first..first + range.index_count as usize];
        fold.u64(indices.len() as u64);
        for &index in indices {
            let vertex = &section.vertices[index as usize];
            for value in vertex.position.iter().chain(&vertex.uv) {
                fold.f32(*value);
            }
            for value in vertex.normal_oct {
                fold.u16(value);
            }
        }
        let texture = section.faces[face].texture_index as usize;
        fold.str(
            geometry
                .texture_names
                .names
                .get(texture)
                .map_or("", String::as_str),
        );
    }
    fold.finish()
}

/// A hull's planes as a set: exit and contact tests take extrema over them,
/// so their order reads nothing.
fn hull_planes(fold: &mut Fold, volume: &BrushVolume) {
    let mut planes: Vec<[u64; 4]> = volume
        .planes
        .iter()
        .map(|plane| {
            let [x, y, z] = plane.normal.to_array().map(f64::to_bits);
            [x, y, z, plane.distance.to_bits()]
        })
        .collect();
    planes.sort_unstable();
    fold.u64(planes.len() as u64);
    for plane in planes {
        for bits in plane {
            fold.u64(bits);
        }
    }
}

/// A kept candidate's sides in stable order: each plane, canonical polygon,
/// texture and projection.
fn hull_sides(fold: &mut Fold, volume: &BrushVolume) {
    let mut sides: Vec<_> = volume.sides.iter().map(|side| (StableSideId::of(side), side)).collect();
    sides.sort_unstable_by_key(|(id, _)| *id);
    fold.u64(sides.len() as u64);
    for (_, side) in sides {
        for value in side.normal.to_array().into_iter().chain([side.distance]) {
            fold.f64(value);
        }
        fold.u64(side.vertices.len() as u64);
        for value in side.vertices.iter().flat_map(|v| v.to_array()) {
            fold.f64(value);
        }
        fold.str(&side.texture);
        match &side.tex_projection {
            TextureProjection::Standard {
                u_offset,
                v_offset,
                angle,
                scale_u,
                scale_v,
            } => {
                fold.u8(0);
                for value in [*u_offset, *v_offset, *angle, *scale_u, *scale_v] {
                    fold.f64(value);
                }
            }
            TextureProjection::Valve {
                u_axis,
                u_offset,
                v_axis,
                v_offset,
                scale_u,
                scale_v,
            } => {
                fold.u8(1);
                for value in u_axis
                    .to_array()
                    .into_iter()
                    .chain([*u_offset])
                    .chain(v_axis.to_array())
                    .chain([*v_offset, *scale_u, *scale_v])
                {
                    fold.f64(value);
                }
            }
        }
    }
}
