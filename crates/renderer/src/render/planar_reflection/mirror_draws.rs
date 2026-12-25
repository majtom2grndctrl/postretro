// Mirror world draws: visible static-world leaves, CPU-culled into direct indexed runs.
// See: context/lib/rendering_pipeline.md §7.3a

use super::*;
use glam::{Vec3, Vec4};
use postretro_render_cpu::planar_reflection::aabb_in_planes;
use postretro_render_data::geometry::{BucketRange, BvhLeaf};

/// One contiguous run of world indices in one material bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MirrorDraw {
    pub bucket: u32,
    pub first_index: u32,
    pub end_index: u32,
}

/// The mirror's world draw list, rebuilt each frame it records into reused
/// storage. Direct draws keep the release indirect-call contract to the main
/// camera cull alone (`indirect_contract_tests.rs`); the mirror walk and its
/// crop bound the leaves it visits.
#[derive(Default)]
pub(super) struct MirrorDraws {
    ranges: crate::VisibleSpanRanges,
    draws: Vec<MirrorDraw>,
    /// The leaves of `draws` outside the cutout buckets, in index order and
    /// merged wherever they abut whatever their bucket: their depth binds no
    /// material, and the index buffer is cell-major, so one cell's buckets
    /// often sit end to end. A cutout's holes need its material, so it keeps
    /// its per-bucket draws.
    depth_runs: Vec<std::ops::Range<u32>>,
}

impl MirrorDraws {
    pub fn clear(&mut self) {
        self.draws.clear();
        self.depth_runs.clear();
    }

    pub fn draws(&self) -> &[MirrorDraw] {
        &self.draws
    }

    pub fn depth_runs(&self) -> &[std::ops::Range<u32>] {
        &self.depth_runs
    }

    /// The leaves of `visible`'s spans (every bucket under `DrawAll` or
    /// without a cell draw index) whose bounds reach inside `planes`, merged
    /// into runs where consecutive leaves of one bucket abut in the index
    /// buffer, and the depth runs over the leaves whose bucket is not a
    /// `cutout`. A `translucent` bucket is in neither: no reflection shows
    /// glass. Allocation-free once warm.
    #[allow(clippy::too_many_arguments)]
    pub fn rebuild(
        &mut self,
        leaves: &[BvhLeaf],
        buckets: &[BucketRange],
        index: Option<&postretro_level_loader::CellDrawIndex>,
        visible: &VisibleCells,
        planes: &[Vec4; 6],
        cutout: impl Fn(u32) -> bool,
        translucent: impl Fn(u32) -> bool,
    ) {
        self.draws.clear();
        self.ranges.rebuild(index, visible, buckets);
        for range in self.ranges.ranges() {
            if translucent(range.material_bucket_id) {
                continue;
            }
            let first = range.first_leaf as usize;
            let end = (first + range.leaf_count as usize).min(leaves.len());
            for leaf in &leaves[first.min(end)..end] {
                if leaf.index_count == 0
                    || !aabb_in_planes(Vec3::from(leaf.aabb_min), Vec3::from(leaf.aabb_max), planes)
                {
                    continue;
                }
                let leaf_end = leaf.index_offset + leaf.index_count;
                match self.draws.last_mut() {
                    Some(last)
                        if last.bucket == range.material_bucket_id
                            && last.end_index == leaf.index_offset =>
                    {
                        last.end_index = leaf_end;
                    }
                    _ => self.draws.push(MirrorDraw {
                        bucket: range.material_bucket_id,
                        first_index: leaf.index_offset,
                        end_index: leaf_end,
                    }),
                }
            }
        }
        self.rebuild_depth_runs(cutout);
    }

    fn rebuild_depth_runs(&mut self, cutout: impl Fn(u32) -> bool) {
        self.depth_runs.clear();
        self.depth_runs.extend(
            self.draws
                .iter()
                .filter(|draw| !cutout(draw.bucket))
                .map(|draw| draw.first_index..draw.end_index),
        );
        self.depth_runs.sort_unstable_by_key(|run| run.start);
        let mut write = 0;
        for read in 0..self.depth_runs.len() {
            if write > 0 && self.depth_runs[write - 1].end == self.depth_runs[read].start {
                self.depth_runs[write - 1].end = self.depth_runs[read].end;
            } else {
                self.depth_runs[write] = self.depth_runs[read].clone();
                write += 1;
            }
        }
        self.depth_runs.truncate(write);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One triangle of `bucket` at `index_offset`.
    fn leaf(bucket: u32, index_offset: u32) -> BvhLeaf {
        BvhLeaf {
            aabb_min: [0.0; 3],
            material_bucket_id: bucket,
            aabb_max: [1.0; 3],
            index_offset,
            index_count: 3,
            cell_id: 0,
            chunk_range_start: 0,
            chunk_range_count: 0,
        }
    }

    // The depth prepass binds no material, so leaves of different buckets
    // that abut in the cell-major index buffer merge into one run there,
    // while the forward list keeps one run per bucket. Same indices either
    // way, so coverage is unchanged.
    #[test]
    fn mirror_depth_runs_merge_abutting_leaves_across_buckets() {
        // Leaves sorted by bucket; one cell's indices interleave the buckets.
        let leaves = [leaf(0, 0), leaf(0, 6), leaf(1, 3), leaf(1, 12)];
        let buckets = [
            BucketRange {
                material_bucket_id: 0,
                first_leaf: 0,
                leaf_count: 2,
            },
            BucketRange {
                material_bucket_id: 1,
                first_leaf: 2,
                leaf_count: 2,
            },
        ];
        // Every plane passes every point.
        let planes = [Vec4::new(0.0, 0.0, 0.0, 1.0); 6];
        let mut draws = MirrorDraws::default();
        draws.rebuild(
            &leaves,
            &buckets,
            None,
            &VisibleCells::DrawAll,
            &planes,
            |_| false,
            |_| false,
        );
        assert_eq!(draws.draws().len(), 4, "one run per leaf");
        assert_eq!(draws.depth_runs(), &[0..9, 12..15]);

        let forward: u32 = draws
            .draws()
            .iter()
            .map(|draw| draw.end_index - draw.first_index)
            .sum();
        let depth: u32 = draws.depth_runs().iter().map(|run| run.len() as u32).sum();
        assert_eq!(forward, depth);

        draws.clear();
        assert!(draws.depth_runs().is_empty());
    }

    // A cutout leaf between two opaque ones abuts both. A run that took it in
    // would write depth across its holes, and the reflection would show the
    // clear colour through them.
    #[test]
    fn mirror_depth_runs_never_join_a_cutout_to_an_opaque_leaf() {
        let leaves = [leaf(0, 0), leaf(0, 6), leaf(1, 3), leaf(2, 9)];
        let buckets = [(0, 0, 2), (1, 2, 1), (2, 3, 1)].map(
            |(material_bucket_id, first_leaf, leaf_count)| BucketRange {
                material_bucket_id,
                first_leaf,
                leaf_count,
            },
        );
        let planes = [Vec4::new(0.0, 0.0, 0.0, 1.0); 6];
        let mut draws = MirrorDraws::default();
        draws.rebuild(
            &leaves,
            &buckets,
            None,
            &VisibleCells::DrawAll,
            &planes,
            |bucket| bucket == 1,
            |_| false,
        );
        assert_eq!(draws.depth_runs(), &[0..3, 6..12]);
        // Forward still draws it, in its own bucket.
        assert!(draws.draws().contains(&MirrorDraw {
            bucket: 1,
            first_index: 3,
            end_index: 6,
        }));
    }

    // Glass is in no reflection: the mirror draws exactly what it draws with
    // the pane deleted.
    #[test]
    fn mirror_draws_leave_out_every_translucent_leaf() {
        let planes = [Vec4::new(0.0, 0.0, 0.0, 1.0); 6];
        let bucket = |material_bucket_id, first_leaf| BucketRange {
            material_bucket_id,
            first_leaf,
            leaf_count: 1,
        };
        let rebuilt = |leaves: &[BvhLeaf], buckets: &[BucketRange], glass| {
            let mut draws = MirrorDraws::default();
            draws.rebuild(
                leaves,
                buckets,
                None,
                &VisibleCells::DrawAll,
                &planes,
                |_| false,
                |bucket| Some(bucket) == glass,
            );
            draws
        };
        let with_pane = [leaf(0, 0), leaf(1, 3), leaf(2, 6)];
        let ranges = [bucket(0, 0), bucket(1, 1), bucket(2, 2)];
        let with = rebuilt(&with_pane, &ranges, Some(1));
        let without = rebuilt(
            &[leaf(0, 0), leaf(2, 6)],
            &[bucket(0, 0), bucket(2, 1)],
            None,
        );
        assert_eq!(with.draws(), without.draws());
        assert_eq!(with.depth_runs(), without.depth_runs());
        assert_eq!(rebuilt(&with_pane, &ranges, None).draws().len(), 3);
    }
}
