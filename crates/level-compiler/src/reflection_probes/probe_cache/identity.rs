// Reflection-probe ray key and identity key: what fixes one probe's primary rays, and those rays over one state of the static geometry.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Stable identity, Reflection-probe locality)

use postretro_level_format::reflection_probes::REFLECTION_PROBE_TILE_BORDER;

use super::fold::{Fold, stable_faces};
use crate::brush_identity::StableSideId;
use crate::cache::CacheKey;
use crate::geometry::GeometryResult;
use crate::map_data::BrushVolume;
use crate::reflection_probes::capture::SUPERSAMPLE_OFFSETS;
use crate::reflection_probes::capture_brushes::CaptureBrushes;
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::exclusion::{ExclusionConstants, ScreenSpaceLayers, classifies};
use crate::reflection_probes::placement::PlacedProbe;
use crate::reflection_probes::probe_reach::ProbeReach;
use crate::reflection_probes::tile::ProbeTile;
use crate::reflection_probes::{STAGE_ID, STAGE_VERSION};

/// The build-wide part of every probe's ray key, folded once, and what
/// each probe's own part reads.
pub(in crate::reflection_probes) struct IdentityScene<'a> {
    prefix: [u8; 32],
    floor_constants: [u8; 4],
    geometry: &'a GeometryResult,
    brushes: CaptureBrushes<'a>,
}

impl<'a> IdentityScene<'a> {
    /// `tracer_epoch` is `ray_traversal::TRACER_EPOCH`: primary rays trace.
    /// Neither the level's ray length nor the shading constants enter: a
    /// ray a longer length newly reaches meets a triangle past the old
    /// bounds, an added one the records' judge sees, and shading reaches the
    /// entry key through the derived inputs. A probe's effective reach does,
    /// in [`Self::ray_key`].
    pub(in crate::reflection_probes) fn new(
        geometry: &'a GeometryResult,
        brushes: CaptureBrushes<'a>,
        constants: &ExclusionConstants,
        glossy_reflections: bool,
        tile: ProbeTile,
        tracer_epoch: u32,
    ) -> Self {
        let mut fold = Fold::new("reflection probe rays");
        fold.u32(tracer_epoch);
        fold.u32(tile.dimension());
        fold.u32(REFLECTION_PROBE_TILE_BORDER);
        for value in SUPERSAMPLE_OFFSETS.iter().flatten() {
            fold.f32(*value);
        }
        // The gate itself: toggling it re-captures even a probe whose
        // placement it leaves unchanged.
        fold.u8(u8::from(glossy_reflections));
        fold.bytes(&constants.key_bytes());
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

    /// `probe`'s ray key `R` under its `exclusion`: everything that fixes
    /// its primary rays and the rules they trace by, its effective reach
    /// included, never the static world they cross. It folds no global entity, face, brush or light index and
    /// no id-52 piece: placement enters as its output, faces and brushes by
    /// stable identity. A probe's records are filed under it.
    pub(in crate::reflection_probes) fn ray_key(
        &self,
        probe: &PlacedProbe,
        exclusion: &ProbeExclusion<'_>,
    ) -> CacheKey {
        let mut fold = Fold::new("reflection probe rays, one probe");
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
        // Effective reach: full keys alike at every fidelity, so a `low`
        // build finds a `high` build's parts, and a clipped one never.
        match exclusion.reach() {
            ProbeReach::Full => fold.u8(0),
            ProbeReach::Clipped(metres) => {
                fold.u8(1);
                fold.f32(metres);
            }
        }
        CacheKey::new(STAGE_ID, STAGE_VERSION, &fold.finish())
    }

    /// The identity key `I = H(R, G)`: `ray_key`'s rays over the static
    /// triangles in their scope, whose digest is `geometry`: the whole set
    /// at full reach, those meeting the reach box when clipped
    /// (`probe_reach::GeometryScope`). A summary is filed under it, since under one `I`
    /// the rays' outcomes are fixed.
    pub(in crate::reflection_probes) fn identity(
        ray_key: &CacheKey,
        geometry: &[u8; 32],
    ) -> CacheKey {
        let mut fold = Fold::new("reflection probe identity");
        fold.digest(ray_key.digest_bytes());
        fold.digest(geometry);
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

/// A kept candidate's sides in stable order: each one's identity (its
/// polygon and texture name), plane and canonical polygon. Their texture
/// projection reaches the entry key through the derived inputs.
fn hull_sides(fold: &mut Fold, volume: &BrushVolume) {
    let mut sides: Vec<_> = volume.sides.iter().map(|side| (StableSideId::of(side), side)).collect();
    sides.sort_unstable_by_key(|(id, _)| *id);
    fold.u64(sides.len() as u64);
    for (id, side) in sides {
        fold.u128(id.polygon);
        fold.u64(id.texture);
        for value in side.normal.to_array().into_iter().chain([side.distance]) {
            fold.f64(value);
        }
        fold.u64(side.vertices.len() as u64);
        for value in side.vertices.iter().flat_map(|v| v.to_array()) {
            fold.f64(value);
        }
    }
}
