// One job's landing on the mirror: its copies, uploads, second writes and table writes, and a swap.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Streaming frame bounds)

use postretro_level_format::lightmap_pool::mask_item;

use super::*;

impl Rig {
    pub(super) fn land_job(&mut self, job: Job) {
        match job {
            Job::Slice {
                kind,
                slice,
                from,
                to,
                holds,
            } => {
                let layer = (EDGE * EDGE) as usize;
                let copied =
                    slice.first as usize * layer..(slice.first + slice.count) as usize * layer;
                let texels = self.generations[kind][from].texels[copied.clone()].to_vec();
                self.generations[kind][to].texels[copied].copy_from_slice(&texels);
                // One a reset or a give-up dropped goes unheard.
                if slice.swap && self.growing[kind] == Some(to) {
                    self.live[kind] = to;
                    self.growing[kind] = None;
                    self.model.generation_landed(kind);
                    self.reached.swaps += 1;
                }
                if holds {
                    self.model.slices_landed();
                }
            }
            Job::Shrink {
                kind,
                slice,
                from,
                to,
                next_table,
                holds,
            } => {
                for copy in &slice.copies {
                    let texels =
                        self.generations[kind][from].read(copy.src, copy.width, copy.height);
                    self.generations[kind][to].write(copy.dst, copy.width, &texels);
                }
                for write in &slice.entries {
                    self.tables[next_table][write.index as usize] = write.entry;
                }
                if slice.swap && self.growing[kind] == Some(to) {
                    self.live[kind] = to;
                    self.growing[kind] = None;
                    self.live_table = next_table;
                    self.next_table = None;
                    self.model.generation_landed(kind);
                    self.reached.shrink_swaps += 1;
                }
                if holds {
                    self.model.slices_landed();
                }
            }
            Job::Plan {
                plan,
                live,
                growing,
                table,
                next_table,
                holds,
            } => {
                self.land_plan(&plan, live, growing);
                for write in plan.writes() {
                    self.tables[table][write.index as usize] = write.entry;
                }
                for write in &plan.next_table_writes {
                    let next = next_table.expect("a second table takes these");
                    self.tables[next][write.index as usize] = write.entry;
                }
                if holds {
                    self.model.slices_landed();
                }
            }
        }
    }

    fn land_plan(
        &mut self,
        plan: &DrainPlan,
        live: PerPool<usize>,
        growing: PerPool<Option<usize>>,
    ) {
        for kind in PoolKind::ALL {
            for copy in &plan.pools[kind].copies {
                assert_ne!(copy.src.layer, copy.dst.layer);
                let pool = &mut self.generations[kind][live[kind]];
                let texels = pool.read(copy.src, copy.width, copy.height);
                pool.write(copy.dst, copy.width, &texels);
                self.reached.repack_copies += 1;
            }
        }
        for upload in &plan.uploads {
            let mut fill = |kind: PoolKind, item: u32, place, (width, height): (u32, u32)| {
                let texels = vec![Some(item); (width * height) as usize];
                self.generations[kind][live[kind]].write(place, width, &texels);
            };
            fill(
                PoolKind::Lightmap,
                upload.block,
                upload.placement,
                (upload.width, upload.height),
            );
            for (plane, place) in upload.planes.iter().enumerate() {
                if let Some(place) = *place {
                    let item = mask_item(upload.block, plane);
                    fill(PoolKind::Mask, item, place, upload.plane_extents[plane]);
                }
            }
        }
        for kind in PoolKind::ALL {
            for copy in &plan.pools[kind].second_writes {
                let to = growing[kind].expect("a second write names a growing generation");
                let texels =
                    self.generations[kind][live[kind]].read(copy.src, copy.width, copy.height);
                let was = self.generations[kind][to].read(copy.dst, copy.width, copy.height);
                self.reached.retenanted +=
                    u32::from(was.iter().any(|&t| t.is_some() && !texels.contains(&t)));
                self.generations[kind][to].write(copy.dst, copy.width, &texels);
                let past = u32::from(self.live[kind] == to);
                if self.generations[kind][to].layers() < self.generations[kind][live[kind]].layers()
                {
                    self.reached.shrink_second_writes += 1;
                    self.reached.shrink_second_writes_past_swap += past;
                } else {
                    self.reached.second_writes += 1;
                    self.reached.second_writes_past_swap += past;
                }
            }
        }
    }
}
