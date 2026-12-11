// Reflection-probe placement memo: placement's probes and warnings, keyed on what placement reads, so a no-op or a light-only edit places nothing.
// See: context/lib/build_pipeline.md §Build Cache

use std::collections::HashSet;

use glam::DVec3;

use super::ReflectionProbeInputs;
use super::facing::Facing;
use super::placement::{PlacedProbe, ProbeLimit, ReflectorFace, ReflectorSource};
use super::placement_log::{self, PlacementLog, PlacementWarning};
use super::plane_basis::PlaneBasis;
use crate::cache::{CacheKey, StageCache};
use crate::digest::{GeometryDigests, GeometryState, fold};
use crate::map_data::MapReflectionVolume;
use crate::partition::{BspChild, BspTree};

/// Stage id of the placement memo.
pub(super) const PLACEMENT_STAGE: &str = "reflection_probe_placement";

/// Bump when placement, its warnings or the entry's layout can change
/// without the key changing, or when the key's composition changes.
///
/// v1: the kept probes, then each warning's target and message.
/// v2: keyed on the geometry placement reads, not the capture's whole
/// geometry.
/// v3: id 52 folds as its build-wide digest, not its serialised bytes.
/// v4: capture points sum over faces in content order, each polygon from
/// its least corner, so a re-save that renumbers faces moves none.
/// v5: the limit folds as the level cap or the per-cell fit's inputs (the
/// reflection distance, both ceilings, id 51, the widened pins and the
/// cells' bounds, flags and face ranges), which drops within each class.
/// v6: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub(super) const PLACEMENT_VERSION: u32 = 6;

/// Entry magic, ahead of the probes.
const MAGIC: &[u8; 4] = b"RPP1";

/// What one stage run did with a memo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MemoUse {
    /// The stage never reached it: nothing to place or capture.
    #[default]
    NotRun,
    /// No cache: it ran without a lookup.
    Uncached,
    Hit,
    Miss,
}

/// The placement memo key's first sections: the geometry placement reads,
/// then the BVH primitives and id 52. Its tracer hits positions through the
/// indices and face ranges, and its box fit reads the hit's normal, so those
/// fold, with each face's stable id, all as the stamped state's component
/// digests. Texture and lightmap UVs, tangents and lightmap and animated
/// blocks stay out: only the capture reads them, so an edit that moves only
/// them, such as an animated light's move re-packing its blocks, still hits
/// placement.
pub(super) fn placement_prefix(
    inputs: &ReflectionProbeInputs<'_>,
) -> anyhow::Result<blake3::Hasher> {
    let geometry = inputs.geometry_digests.ok_or_else(|| {
        anyhow::anyhow!("a cached reflection-probe build needs the stamped geometry's digests")
    })?;
    debug_assert_eq!(geometry.state, GeometryState::Stamped);
    let mut hasher = placement_geometry(geometry);
    let primitives: Vec<u8> = inputs
        .primitives
        .iter()
        .flat_map(|p| [p.index_offset, p.index_count])
        .flat_map(u32::to_le_bytes)
        .collect();
    hasher.update(b"bvh primitives");
    hasher.update(&(primitives.len() as u64).to_le_bytes());
    hasher.update(&primitives);
    fold(
        &mut hasher,
        "environment volumes",
        inputs.environment_volumes.digest()?,
    );
    Ok(hasher)
}

/// The geometry [`placement_prefix`] folds, by component digest.
pub(super) fn placement_geometry(geometry: &GeometryDigests) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    for (label, digest) in [
        ("vertex positions", geometry.positions),
        ("vertex normals", geometry.normals),
        ("indices", geometry.indices),
        ("face ranges", geometry.face_ranges),
        ("face geometry ids", geometry.face_geometry_ids),
        ("face variants", geometry.face_variants),
    ] {
        fold(&mut hasher, label, digest);
    }
    hasher
}

/// What placement reads: `scene`, the geometry its tracer and box fit read
/// with the BVH primitives and id 52 ([`placement_prefix`]), then
/// the authored boxes, the glossy world faces (their geometry, texture keys,
/// `.prm` and the gate already decided them), the compiler BSP and its
/// exterior leaves (the capture-point classifier) and the `limit`. No
/// per-probe capture key folds the limit, so a new limit captures only the
/// probes it newly keeps.
pub(super) fn placement_key(
    scene: &blake3::Hasher,
    authored: &[MapReflectionVolume],
    world_faces: &[ReflectorFace],
    tree: &BspTree,
    exterior_leaves: &HashSet<usize>,
    limit: &ProbeLimit<'_>,
) -> CacheKey {
    let mut hasher = blake3::Hasher::new();
    hasher.update(scene.finalize().as_bytes());
    hasher.update(&crate::ray_traversal::TRACER_EPOCH.to_le_bytes());
    match limit {
        ProbeLimit::LevelCap(cap) => {
            hasher.update(&[0]);
            hasher.update(&(*cap as u64).to_le_bytes());
        }
        ProbeLimit::CellFit(fit) => {
            hasher.update(&[1]);
            fit.fold_key(&mut hasher);
        }
    }
    hasher.update(&(authored.len() as u64).to_le_bytes());
    for volume in authored {
        hasher.update(&volume.source_entity.to_le_bytes());
        hasher.update(&(volume.source_label.len() as u64).to_le_bytes());
        hasher.update(volume.source_label.as_bytes());
        for value in volume.min.iter().chain(&volume.max) {
            hasher.update(&value.to_le_bytes());
        }
        match volume.capture_offset {
            Some([x, z]) => {
                hasher.update(&[1]);
                hasher.update(&x.to_le_bytes());
                hasher.update(&z.to_le_bytes());
            }
            None => {
                hasher.update(&[0]);
            }
        }
    }
    hasher.update(&(world_faces.len() as u64).to_le_bytes());
    for face in world_faces {
        fold_reflector_face(&mut hasher, face);
    }
    fold_bsp(&mut hasher, tree, exterior_leaves);
    CacheKey::new(
        PLACEMENT_STAGE,
        PLACEMENT_VERSION,
        hasher.finalize().as_bytes(),
    )
}

fn fold_reflector_face(hasher: &mut blake3::Hasher, face: &ReflectorFace) {
    match face.source {
        ReflectorSource::Fluid { volume, face } => {
            hasher.update(&[0]);
            hasher.update(&volume.to_le_bytes());
            hasher.update(&face.to_le_bytes());
        }
        ReflectorSource::World { face } => {
            hasher.update(&[1]);
            hasher.update(&face.to_le_bytes());
        }
    }
    let g = &face.geometry;
    fold_dvec3s(hasher, [g.normal, g.centroid, face.min, face.max]);
    hasher.update(&g.area.to_le_bytes());
    fold_facing(hasher, &face.facing);
    hasher.update(&(face.outline.len() as u64).to_le_bytes());
    for point in &face.outline {
        hasher.update(&point.x.to_le_bytes());
        hasher.update(&point.y.to_le_bytes());
    }
}

fn fold_facing(hasher: &mut blake3::Hasher, facing: &Facing) {
    match facing {
        Facing::Up => {
            hasher.update(&[0]);
        }
        Facing::Other(basis) => {
            hasher.update(&[1]);
            fold_dvec3s(hasher, basis.frame());
        }
    }
}

fn fold_dvec3s(hasher: &mut blake3::Hasher, values: impl IntoIterator<Item = DVec3>) {
    for value in values {
        for component in value.to_array() {
            hasher.update(&component.to_le_bytes());
        }
    }
}

/// The classifier's tree: every node's plane and children, every leaf's
/// solidity and exterior flag.
fn fold_bsp(hasher: &mut blake3::Hasher, tree: &BspTree, exterior_leaves: &HashSet<usize>) {
    let child = |hasher: &mut blake3::Hasher, child: &BspChild| {
        let (tag, index) = match child {
            BspChild::Node(index) => (0u8, *index),
            BspChild::Leaf(index) => (1u8, *index),
        };
        hasher.update(&[tag]);
        hasher.update(&(index as u64).to_le_bytes());
    };
    hasher.update(&(tree.nodes.len() as u64).to_le_bytes());
    for node in &tree.nodes {
        fold_dvec3s(hasher, [node.plane_normal]);
        hasher.update(&node.plane_distance.to_le_bytes());
        child(hasher, &node.front);
        child(hasher, &node.back);
    }
    hasher.update(&(tree.leaves.len() as u64).to_le_bytes());
    for (index, leaf) in tree.leaves.iter().enumerate() {
        hasher.update(&[
            u8::from(leaf.is_solid),
            u8::from(exterior_leaves.contains(&index)),
        ]);
    }
}

/// The probes `place` keeps, from the memo under `memo` when it holds them,
/// its warnings replayed; else from `place`, whose probes and warnings the
/// memo then keeps. A failed placement stores nothing.
pub(super) fn place_or_replay(
    memo: Option<(&StageCache, &CacheKey)>,
    place: impl FnOnce(&PlacementLog) -> anyhow::Result<Vec<PlacedProbe>>,
) -> anyhow::Result<(Vec<PlacedProbe>, MemoUse)> {
    if let Some((cache, key)) = memo
        && let Some((probes, warnings)) = cache.get(key).and_then(|bytes| {
            decode(&bytes)
                .map_err(|e| log::warn!("[cache] corrupt {PLACEMENT_STAGE} entry, re-placing: {e}"))
                .ok()
        })
    {
        log::info!(
            "[cache] {PLACEMENT_STAGE} hit ({} probe(s), {} warning(s) replayed)",
            probes.len(),
            warnings.len()
        );
        placement_log::replay(&warnings);
        return Ok((probes, MemoUse::Hit));
    }
    if memo.is_some() {
        log::info!("[cache] {PLACEMENT_STAGE} miss");
    }
    let log = PlacementLog::default();
    let probes = place(&log)?;
    let use_ = match memo {
        Some((cache, key)) => {
            cache.put(key, &encode(&probes, &log.into_warnings()));
            MemoUse::Miss
        }
        None => MemoUse::Uncached,
    };
    Ok((probes, use_))
}

fn encode(probes: &[PlacedProbe], warnings: &[PlacementWarning]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    let u32s = |out: &mut Vec<u8>, values: &[u32]| {
        out.extend_from_slice(&(values.len() as u32).to_le_bytes());
        for value in values {
            out.extend_from_slice(&value.to_le_bytes());
        }
    };
    let text = |out: &mut Vec<u8>, value: &str| {
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(value.as_bytes());
    };
    out.extend_from_slice(&(probes.len() as u32).to_le_bytes());
    for probe in probes {
        out.extend_from_slice(&probe.source_entity.to_le_bytes());
        out.push(u8::from(probe.authored));
        for value in probe
            .box_min
            .iter()
            .chain(&probe.box_max)
            .chain(&probe.capture_point)
        {
            out.extend_from_slice(&value.to_le_bytes());
        }
        match probe.facing {
            Facing::Up => out.push(0),
            Facing::Other(basis) => {
                out.push(1);
                for value in basis.frame() {
                    for component in value.to_array() {
                        out.extend_from_slice(&component.to_le_bytes());
                    }
                }
            }
        }
        out.extend_from_slice(&probe.bound_area.to_le_bytes());
        let fluid: Vec<u32> = probe
            .fluid_faces
            .iter()
            .flat_map(|&(volume, face)| [volume, face])
            .collect();
        u32s(&mut out, &fluid);
        u32s(&mut out, &probe.world_faces);
    }
    out.extend_from_slice(&(warnings.len() as u32).to_le_bytes());
    for warning in warnings {
        text(&mut out, &warning.target);
        text(&mut out, &warning.message);
    }
    out
}

fn decode(bytes: &[u8]) -> anyhow::Result<(Vec<PlacedProbe>, Vec<PlacementWarning>)> {
    let mut read = Reader { bytes, at: 0 };
    anyhow::ensure!(read.take(4)? == MAGIC, "not a placement entry");
    let probe_count = read.u32()?;
    let mut probes = Vec::new();
    for _ in 0..probe_count {
        let source_entity = read.u32()?;
        let authored = match read.u8()? {
            0 => false,
            1 => true,
            other => anyhow::bail!("authored flag {other}"),
        };
        let mut f32x3 =
            || -> anyhow::Result<[f32; 3]> { Ok([read.f32()?, read.f32()?, read.f32()?]) };
        let (box_min, box_max, capture_point) = (f32x3()?, f32x3()?, f32x3()?);
        let facing = match read.u8()? {
            0 => Facing::Up,
            1 => {
                let mut dvec3 = || -> anyhow::Result<DVec3> {
                    Ok(DVec3::new(read.f64()?, read.f64()?, read.f64()?))
                };
                Facing::Other(PlaneBasis::from_frame([dvec3()?, dvec3()?, dvec3()?]))
            }
            other => anyhow::bail!("facing tag {other}"),
        };
        let bound_area = read.f64()?;
        let fluid = read.u32s()?;
        anyhow::ensure!(fluid.len() % 2 == 0, "odd fluid face list");
        let fluid_faces = fluid
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[volume, face]| (volume, face))
            .collect();
        let world_faces = read.u32s()?;
        probes.push(PlacedProbe {
            source_entity,
            authored,
            box_min,
            box_max,
            capture_point,
            facing,
            bound_area,
            fluid_faces,
            world_faces,
        });
    }
    let warning_count = read.u32()?;
    let mut warnings = Vec::new();
    for _ in 0..warning_count {
        warnings.push(PlacementWarning {
            target: read.text()?,
            message: read.text()?,
        });
    }
    anyhow::ensure!(read.at == bytes.len(), "trailing bytes");
    Ok((probes, warnings))
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, len: usize) -> anyhow::Result<&[u8]> {
        let end = self
            .at
            .checked_add(len)
            .filter(|&end| end <= self.bytes.len())
            .ok_or_else(|| anyhow::anyhow!("truncated entry"))?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn array<const N: usize>(&mut self) -> anyhow::Result<[u8; N]> {
        Ok(self.take(N)?.try_into().expect("took N bytes"))
    }

    fn u8(&mut self) -> anyhow::Result<u8> {
        Ok(self.array::<1>()?[0])
    }

    fn u32(&mut self) -> anyhow::Result<u32> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    fn f32(&mut self) -> anyhow::Result<f32> {
        Ok(f32::from_le_bytes(self.array()?))
    }

    fn f64(&mut self) -> anyhow::Result<f64> {
        Ok(f64::from_le_bytes(self.array()?))
    }

    fn u32s(&mut self) -> anyhow::Result<Vec<u32>> {
        let len = self.u32()? as usize;
        let bytes = self.take(
            len.checked_mul(4)
                .ok_or_else(|| anyhow::anyhow!("list overflow"))?,
        )?;
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&word| u32::from_le_bytes(word))
            .collect())
    }

    fn text(&mut self) -> anyhow::Result<String> {
        let len = self.u32()? as usize;
        Ok(String::from_utf8(self.take(len)?.to_vec())?)
    }
}
