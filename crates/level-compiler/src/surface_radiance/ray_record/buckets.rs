// Which chunk a sample's records live in: patches by a world cell of their centroid, probes by lattice brick.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// A bucket is a pure function of the sample's key, never of its rank, so an
// edit moves no other sample between chunks: a chunk whose samples' rays the
// edit leaves alone is the baseline's file, referenced again.

use super::super::patches::PatchSet;
use crate::sh_bake::{ProbeGridLayout, ProbeLatticeCoord};

/// Edge of a patch bucket's world cell, in metres.
pub(crate) const PATCH_BUCKET_M: f32 = 4.0;
/// Probes per axis of a probe brick: the affinity grid's factor, so a brick
/// is one affinity cell.
pub(crate) const PROBE_BRICK: i32 = 4;

/// One chunk's worth of samples: its bucket and its members' indices in the
/// patch set or the probe grid, ascending.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bucket {
    pub(crate) coord: [i32; 3],
    pub(crate) members: Vec<u32>,
}

/// Host bytes a bucket plan over `samples` in at most `buckets` buckets
/// holds, with the sort that builds it.
pub(crate) fn plan_bytes(samples: u64, buckets: u64) -> Option<u64> {
    let pairs = samples.checked_mul(size_of::<([i32; 3], u32)>() as u64)?;
    let members = samples.checked_mul(size_of::<u32>() as u64)?;
    let rows = buckets.checked_mul(size_of::<Bucket>() as u64)?;
    pairs.checked_add(members)?.checked_add(rows)
}

/// The patch bucket of a centroid.
pub(crate) fn patch_bucket(centroid: glam::Vec3) -> [i32; 3] {
    (centroid / PATCH_BUCKET_M).floor().as_ivec3().to_array()
}

/// The brick of a probe.
pub(crate) fn probe_brick(coord: ProbeLatticeCoord) -> [i32; 3] {
    coord.0.map(|c| c.div_euclid(PROBE_BRICK))
}

/// Every patch, bucketed, in ascending bucket order.
pub(crate) fn patch_buckets(patches: &PatchSet) -> Vec<Bucket> {
    group(
        patches
            .patches()
            .iter()
            .enumerate()
            .map(|(index, patch)| (patch_bucket(patch.centroid), index as u32))
            .collect(),
    )
}

/// Every probe of `layout`, valid or not, bricked, in ascending brick order.
pub(crate) fn probe_bricks(layout: &ProbeGridLayout) -> Vec<Bucket> {
    group(
        (0..layout.total_probes())
            .map(|probe| (probe_brick(layout.lattice_coord(probe)), probe as u32))
            .collect(),
    )
}

/// The largest bucket a patch set's plan holds, for the gate's price of one
/// chunk per worker, and the bucket count.
pub(crate) fn largest_patch_bucket(patches: &PatchSet) -> (u64, u64) {
    let buckets = patch_buckets(patches);
    let largest = buckets
        .iter()
        .map(|bucket| bucket.members.len() as u64)
        .max()
        .unwrap_or(0);
    (largest, buckets.len() as u64)
}

fn group(mut pairs: Vec<([i32; 3], u32)>) -> Vec<Bucket> {
    pairs.sort_unstable();
    let mut buckets: Vec<Bucket> = Vec::new();
    for (coord, index) in pairs {
        match buckets.last_mut() {
            Some(bucket) if bucket.coord == coord => bucket.members.push(index),
            _ => buckets.push(Bucket {
                coord,
                members: vec![index],
            }),
        }
    }
    buckets
}
