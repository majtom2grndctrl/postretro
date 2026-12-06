// The SH ray-chunk memo's keys: a chunk's records, the triangles they name, and per pass the source its faces hold.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// Every digest here is recomputed each build and folds only into a key: no
// entry stores one. Hashing is serial within a work item, which holds a
// governor permit (`crate::digest`'s rule): a parallel hash would take cores
// `-j` does not grant.

use glam::Vec3;
use rayon::prelude::*;

use super::super::super::gather::PatchLookup;
use super::super::super::patches::{Patch, PatchSet, Side};
use super::super::record::{PatchSampleKey, RayRecord, ray_constants_digest};
use super::super::resolve::TriangleResolver;
use super::ChunkPass;
use crate::bake_control::BakeControl;
use crate::geometry::{GeometryResult, StableTriangleId};
use crate::sh_bake::{ProbeGridLayout, ProbeLatticeCoord, fold_depth_tile_constants, vec3_from};
use crate::surface_materials::stats::BounceMaterials;

/// Faces one governed work item digests.
const FACES_PER_BATCH: usize = 1024;

/// Which sides of a face's patches a pass reads where its rays hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadSides {
    /// Both sides: the first later bounce reads bounce one, the probe
    /// gather the final sum.
    Both,
    /// Front sides: a later bounce past the first reads the previous one,
    /// and a back-side hit reads black there.
    Front,
}

impl ReadSides {
    fn sides(self) -> &'static [Side] {
        match self {
            Self::Both => &Side::BOTH,
            Self::Front => &[Side::Front],
        }
    }

    fn tag(self) -> u8 {
        match self {
            Self::Both => 0,
            Self::Front => 1,
        }
    }
}

/// One pass's source radiance per face of the patch set, by bit digest:
/// what a ray hitting that face can read in this pass, on the sides the
/// pass reads. Rebuilt every pass of every build; never stored.
pub(crate) struct FaceSources {
    sides: ReadSides,
    digests: Vec<[u8; 32]>,
    #[cfg(test)]
    _held: crate::live_bytes::Held,
}

/// Host bytes one pass's [`FaceSources`] over `faces` faces holds.
pub(crate) fn face_sources_bytes(faces: u64) -> Option<u64> {
    faces.checked_mul(size_of::<[u8; 32]>() as u64)
}

impl FaceSources {
    /// Every face's digest of `value(patch, side)` over its patches in
    /// order, on `sides`, each face hashed serially, a batch of faces per
    /// governor permit.
    pub(crate) fn of(
        patches: &PatchSet,
        sides: ReadSides,
        value: impl Fn(u32, Side) -> Vec3 + Sync,
        control: &BakeControl,
    ) -> Self {
        let mut digests = vec![[0u8; 32]; patches.face_count()];
        digests
            .par_chunks_mut(FACES_PER_BATCH)
            .enumerate()
            .for_each(|(batch, out)| {
                let _permit = control.governor().enter();
                for (at, slot) in out.iter_mut().enumerate() {
                    let face = (batch * FACES_PER_BATCH + at) as u32;
                    let mut hasher = blake3::Hasher::new();
                    hasher.update(b"postretro sh ray chunk face source v1\0");
                    let range = patches.face_range(face);
                    hasher.update(&(range.len() as u64).to_le_bytes());
                    for patch in range {
                        for &side in sides.sides() {
                            for channel in value(patch as u32, side).to_array() {
                                hasher.update(&channel.to_bits().to_le_bytes());
                            }
                        }
                    }
                    *slot = *hasher.finalize().as_bytes();
                }
            });
        Self {
            sides,
            #[cfg(test)]
            _held: crate::live_bytes::hold_vec(super::MEMO_KIND, &digests),
            digests,
        }
    }

    fn digest(&self, face: u32) -> &[u8; 32] {
        &self.digests[face as usize]
    }
}

/// What a chunk's key reads beside the pass: a digest of its records, the
/// triangles they name and everything its samples gather with, and the
/// faces those triangles lie on. Built once per chunk per build; a patch
/// bucket's is held from the first later bounce to the last.
pub(crate) struct ChunkKeyBase {
    digest: [u8; 32],
    /// Every patch-set face a triangle its records name lies on, once, in
    /// stable face-id order.
    faces: Box<[u32]>,
}

/// Host bytes a [`ChunkKeyBase`] holds beside itself for `faces` faces.
pub(crate) fn key_base_heap_bytes(faces: u64) -> Option<u64> {
    faces.checked_mul(size_of::<u32>() as u64)
}

impl ChunkKeyBase {
    /// The key input of this chunk's entry for `pass`, reading `sources`:
    /// the base, the pass and the sides it reads, then each named face's
    /// source. The pass is folded, so no two passes share an entry.
    pub(crate) fn pass_key(&self, pass: ChunkPass, sources: &FaceSources) -> [u8; 32] {
        debug_assert_eq!(pass.sides(), sources.sides);
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro sh ray chunk pass v1\0");
        hasher.update(&self.digest);
        hasher.update(&pass.key_tag().to_le_bytes());
        hasher.update(&[sources.sides.tag()]);
        hasher.update(&(self.faces.len() as u64).to_le_bytes());
        for &face in &self.faces {
            hasher.update(sources.digest(face));
        }
        *hasher.finalize().as_bytes()
    }

    /// Faces the base names, for the test ledger.
    #[cfg(test)]
    pub(crate) fn face_count(&self) -> usize {
        self.faces.len()
    }
}

/// What every chunk's base folds first: the memo's kind, the tracer's
/// identity (the epoch, the fixed rays and every constant that places one,
/// and the patch lookup a hit reads through), and the id-34 volume's stage
/// version, which stands for the gather code a key does not fold (lookup,
/// reflected radiance, SH accumulation, depth-tile scoring). Bumping it
/// re-keys the chunk memo with the volume.
fn tracer_prefix(kind: &[u8]) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(kind);
    hasher.update(&crate::ray_traversal::TRACER_EPOCH.to_le_bytes());
    hasher.update(&ray_constants_digest());
    hasher.update(&[PatchLookup::PRODUCTION.key_tag()]);
    hasher.update(&crate::surface_radiance::SH_BASE_VOLUME_STAGE_VERSION.to_le_bytes());
    hasher
}

/// Fold a record set's named triangles: each distinct record but the miss,
/// ascending, with the stable id of every current triangle it names, in id
/// order (a record names every current triangle its value folds from).
/// Returns the patch-set faces those triangles lie on, once each, in stable
/// face-id order.
fn fold_named_triangles(
    hasher: &mut blake3::Hasher,
    geometry: &GeometryResult,
    patches: &PatchSet,
    resolver: &TriangleResolver,
    records: &[u32],
) -> Box<[u32]> {
    let mut distinct = records.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    distinct.retain(|&record| !RayRecord(record).is_miss());
    hasher.update(&(distinct.len() as u64).to_le_bytes());
    let mut faces: Vec<(StableTriangleId, u32)> = Vec::new();
    let mut named: Vec<(StableTriangleId, Option<u32>)> = Vec::new();
    for record in distinct {
        named.clear();
        named.extend(
            resolver
                .candidates(RayRecord(record))
                .iter()
                .map(|&offset| {
                    (
                        geometry.triangle_id(offset),
                        patches.face_of_triangle(offset),
                    )
                }),
        );
        named.sort_unstable_by_key(|&(id, _)| id);
        hasher.update(&record.to_le_bytes());
        hasher.update(&(named.len() as u64).to_le_bytes());
        for &(id, face) in &named {
            hasher.update(&id.face.geometry.to_le_bytes());
            hasher.update(&id.face.variant.to_le_bytes());
            hasher.update(&id.ordinal.to_le_bytes());
            if let Some(face) = face {
                faces.push((id, face));
            }
        }
    }
    // One entry per face, ordered by its stable id (its triangles' ids
    // share it, so the first of each face's sorts it).
    faces.sort_unstable_by_key(|&(id, face)| (id.face, face));
    faces.dedup_by_key(|&mut (_, face)| face);
    faces.into_iter().map(|(_, face)| face).collect()
}

/// What a patch's records are filed under and what its gather reflects
/// with: the sample key's fields and its resolved bounce albedo.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct PatchIdentity {
    key: PatchSampleKey,
    albedo: Option<[u32; 3]>,
}

impl PatchIdentity {
    fn of(geometry: &GeometryResult, materials: Option<&BounceMaterials>, patch: &Patch) -> Self {
        Self {
            key: PatchSampleKey::of(geometry, patch),
            albedo: materials
                .and_then(|materials| materials.resolved_albedo(patch.texture_index))
                .map(|albedo| albedo.to_array().map(f32::to_bits)),
        }
    }

    fn fold(&self, hasher: &mut blake3::Hasher) {
        hasher.update(&self.key.face_geometry.to_le_bytes());
        for c in self.key.cell {
            hasher.update(&c.to_le_bytes());
        }
        hasher.update(&self.key.seed.to_le_bytes());
        hasher.update(&[u8::from(self.albedo.is_some())]);
        for word in self.albedo.unwrap_or_default() {
            hasher.update(&word.to_le_bytes());
        }
    }
}

/// A patch bucket's base and the order its outputs are stored in: its
/// members sorted by what they gather with (sample key, then albedo), so a
/// renumbering that reorders the bucket's members keys and stores alike.
/// `records` holds each member's rays in member order.
pub(crate) fn patch_bucket_base(
    geometry: &GeometryResult,
    materials: Option<&BounceMaterials>,
    patches: &PatchSet,
    resolver: &TriangleResolver,
    members: &[u32],
    records: &[u32],
) -> (ChunkKeyBase, Box<[u32]>) {
    let per = records.len() / members.len().max(1);
    debug_assert_eq!(per * members.len(), records.len());
    let identities: Vec<PatchIdentity> = members
        .iter()
        .map(|&index| PatchIdentity::of(geometry, materials, &patches.patches()[index as usize]))
        .collect();
    let mut order: Vec<u32> = (0..members.len() as u32).collect();
    order.sort_by_key(|&member| identities[member as usize]);
    let mut hasher: blake3::Hasher = tracer_prefix(b"postretro sh ray chunk: patch bucket v1\0");
    hasher.update(&(members.len() as u64).to_le_bytes());
    hasher.update(&(per as u64).to_le_bytes());
    for &member in &order {
        let member = member as usize;
        identities[member].fold(&mut hasher);
        for record in &records[member * per..(member + 1) * per] {
            hasher.update(&record.to_le_bytes());
        }
    }
    let faces = fold_named_triangles(&mut hasher, geometry, patches, resolver, records);
    (
        ChunkKeyBase {
            digest: *hasher.finalize().as_bytes(),
            faces,
        },
        order.into_boxed_slice(),
    )
}

/// The offsets toward the 26 lattice neighbours a probe's depth tile scores
/// against, in the order `sh_bake::visibility_change` visits them.
fn neighbour_offsets() -> impl Iterator<Item = [i32; 3]> {
    (-1..=1).flat_map(|z| {
        (-1..=1).flat_map(move |y| {
            (-1..=1)
                .map(move |x| [x, y, z])
                .filter(|&offset| offset != [0, 0, 0])
        })
    })
}

/// Bit `n` set when the `n`th lattice neighbour of `probe` is a valid probe
/// of `layout`; one outside the grid reads invalid, as the tile score skips
/// it.
fn neighbour_validity(layout: &ProbeGridLayout, probe: usize) -> u32 {
    let at = layout.lattice_coord(probe).0;
    neighbour_offsets()
        .enumerate()
        .fold(0u32, |mask, (bit, offset)| {
            let coord = ProbeLatticeCoord(std::array::from_fn(|axis| at[axis] + offset[axis]));
            let valid = layout
                .probe_of(coord)
                .is_some_and(|neighbour| layout.validity[neighbour] != 0);
            mask | (u32::from(valid) << bit)
        })
}

/// A probe brick's base: the grid's spacing (cell size and far sentinel),
/// the depth tiles' constants and cap, and per member in brick order its
/// lattice coordinate, validity, position, every lattice neighbour's
/// validity, and, when valid, its records. `records` holds the valid
/// members' rays in member order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn probe_brick_base(
    geometry: &GeometryResult,
    patches: &PatchSet,
    resolver: &TriangleResolver,
    layout: &ProbeGridLayout,
    probe_spacing: f32,
    tile_cap: u32,
    members: &[u32],
    records: &[u32],
    per: usize,
) -> ChunkKeyBase {
    let mut hasher: blake3::Hasher = tracer_prefix(b"postretro sh ray chunk: probe brick v1\0");
    fold_depth_tile_constants(&mut hasher, tile_cap);
    hasher.update(&probe_spacing.to_bits().to_le_bytes());
    for v in layout.cell_size {
        hasher.update(&v.to_bits().to_le_bytes());
    }
    hasher.update(&layout.far_sentinel.to_bits().to_le_bytes());
    hasher.update(&(members.len() as u64).to_le_bytes());
    hasher.update(&(per as u64).to_le_bytes());
    let mut rays = records.chunks_exact(per.max(1));
    for &probe in members {
        let probe = probe as usize;
        for c in layout.lattice_coord(probe).0 {
            hasher.update(&c.to_le_bytes());
        }
        let valid = layout.validity[probe] != 0;
        hasher.update(&[u8::from(valid)]);
        for v in vec3_from(layout.probe_positions[probe]).to_array() {
            hasher.update(&v.to_bits().to_le_bytes());
        }
        hasher.update(&neighbour_validity(layout, probe).to_le_bytes());
        if valid {
            let probe_records = rays
                .next()
                .expect("one record row per valid member of the brick");
            for record in probe_records {
                hasher.update(&record.to_le_bytes());
            }
        }
    }
    debug_assert!(
        rays.next().is_none(),
        "no record row past the valid members"
    );
    let faces = fold_named_triangles(&mut hasher, geometry, patches, resolver, records);
    ChunkKeyBase {
        digest: *hasher.finalize().as_bytes(),
        faces,
    }
}
