// The probe gather driven by ray records: one work item per probe brick, served by the ray-chunk memo or gathered over its hits.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::time::Instant;

use rayon::prelude::*;

use super::chunk_memo::{
    ChunkKeyBase, ChunkPass, FaceSources, StoredMoments, StoredProbe, decode_brick, encode_brick,
};
use super::items::ResolvedBrick;
use super::session::RecordSession;
use crate::bake_control::BakeControl;
use crate::reporter::UnitKind;
use crate::sh_bake::{BakedProbe, ProbeGather, ProbeGridLayout, RadianceSource, RaytracingCtx};
use crate::surface_radiance::PatchGather;

/// Every probe of `layout` gathered through `gather`, brick by brick: a
/// valid probe over the hits its records re-evaluate to or its rays trace,
/// an invalid one over none. A brick whose ray-chunk memo entry holds takes
/// its probes and their depth-tile candidates from it, resolving no ray
/// where its records stand as read, and offers the candidates to the
/// gather's selector as a gathered brick would. Each brick takes a governor
/// permit; each probe advances progress by one, fresh when one of its rays
/// traced, as the traced gather does. Returns the probes in grid order,
/// each exactly as the traced gather bakes it.
pub(crate) fn gather_recorded_probes(
    records: &RecordSession<'_>,
    ctx: &RaytracingCtx<'_>,
    layout: &ProbeGridLayout,
    gather: &ProbeGather<'_>,
    patches: &PatchGather<'_>,
    control: &BakeControl,
) -> Vec<BakedProbe> {
    #[cfg(test)]
    let _gathered = crate::live_bytes::hold(
        "dense SH volume",
        gathered_bytes(layout.total_probes() as u64).unwrap_or(0),
    );
    let started = Instant::now();
    let radiance = patches.radiance();
    let sources = FaceSources::of(
        patches.patches(),
        ChunkPass::ProbeGather.sides(),
        |patch, side| radiance.get(patch, side),
        control,
    );
    records.memo.note_face_sources(started.elapsed());
    let brick = BrickGather {
        records,
        ctx,
        layout,
        gather,
        patches,
        sources: &sources,
    };
    let gathered: Vec<Vec<(usize, BakedProbe)>> = (0..records.probe_items())
        .into_par_iter()
        .map(|item| {
            let _permit = control.governor().enter();
            brick.gather(item, control)
        })
        .collect();
    drop(sources);
    let mut probes = vec![BakedProbe::default(); layout.total_probes()];
    for (probe, baked) in gathered.into_iter().flatten() {
        probes[probe] = baked;
    }
    probes
}

/// Host bytes the recorded gather holds beside the dense volume: every
/// probe's result collected by brick before it lands in grid order.
pub(crate) fn gathered_bytes(probes: u64) -> Option<u64> {
    probes.checked_mul(size_of::<(usize, BakedProbe)>() as u64)
}

/// The recorded gather's shared inputs, for its work items.
struct BrickGather<'g> {
    records: &'g RecordSession<'g>,
    ctx: &'g RaytracingCtx<'g>,
    layout: &'g ProbeGridLayout,
    gather: &'g ProbeGather<'g>,
    patches: &'g PatchGather<'g>,
    sources: &'g FaceSources,
}

impl BrickGather<'_> {
    /// Brick `item`'s probes, members in brick order.
    fn gather(&self, item: usize, control: &BakeControl) -> Vec<(usize, BakedProbe)> {
        let records = self.records;
        let members = records.probe_members(item);
        let valid: Vec<bool> = members
            .iter()
            .map(|&probe| self.layout.validity[probe as usize] != 0)
            .collect();
        if !valid.contains(&true) {
            records.skip_probe_brick(item);
            control.advance(UnitKind::Cached, members.len());
            return members
                .iter()
                .map(|&probe| (probe as usize, BakedProbe::default()))
                .collect();
        }
        let state = records.read_probe_chunk(self.layout, item);
        // Records kept as read key the brick before any ray resolves.
        let kept = records
            .kept_probe_records(self.layout, item, &state)
            .map(|kept| {
                let base = self.key(item, &kept);
                (kept, base)
            });
        let missed = match kept {
            Some((kept, base)) => match self.lookup(item, &base, &valid) {
                Ok(stored) => {
                    records.serve_probe_brick(self.layout, item);
                    return self.serve(members, stored, &[], control);
                }
                Err(input) => Some((kept, input)),
            },
            None => None,
        };
        let resolved = records.resolve_probe_brick(self.ctx, self.layout, item, state);
        // A kept record always resolves where no triangle changed; one that
        // did not is keyed again from what this build settled.
        let input = match missed {
            Some((kept, input)) if kept == resolved.records => input,
            _ => {
                let base = self.key(item, &resolved.records);
                match self.lookup(item, &base, &valid) {
                    Ok(stored) => return self.serve(members, stored, &resolved.fresh, control),
                    Err(input) => input,
                }
            }
        };
        self.evaluate(members, &resolved, &input, control)
    }

    fn key(&self, item: usize, records: &[u32]) -> ChunkKeyBase {
        self.records.probe_key(
            self.patches.patches(),
            self.layout,
            self.gather.tile_cap(),
            item,
            records,
        )
    }

    /// Brick `item`'s stored probes, or on a miss the key input they file
    /// under.
    fn lookup(
        &self,
        item: usize,
        base: &ChunkKeyBase,
        valid: &[bool],
    ) -> Result<Vec<StoredProbe>, [u8; 32]> {
        let memo = &self.records.memo;
        let input = memo.pass_key(ChunkPass::ProbeGather, base, self.sources);
        memo.get(
            ChunkPass::ProbeGather,
            self.records.probe_coord(item),
            &input,
            |bytes| decode_brick(bytes, valid),
        )
        .ok_or(input)
    }

    /// The brick's probes from its entry, each valid one's depth-tile
    /// candidate offered to the selector. `fresh` is per valid member
    /// whether a ray of it traced this build.
    fn serve(
        &self,
        members: &[u32],
        stored: Vec<StoredProbe>,
        fresh: &[bool],
        control: &BakeControl,
    ) -> Vec<(usize, BakedProbe)> {
        let mut nth_valid = 0;
        members
            .iter()
            .zip(stored)
            .map(|(&probe, stored)| {
                let probe = probe as usize;
                let baked = match stored {
                    StoredProbe::Invalid => {
                        control.advance(UnitKind::Cached, 1);
                        BakedProbe::default()
                    }
                    StoredProbe::Valid {
                        probe: moments,
                        candidate,
                    } => {
                        if let Some(candidate) = &candidate {
                            self.gather.serve_candidate(probe, candidate);
                        }
                        control.advance(kind(fresh, nth_valid), 1);
                        nth_valid += 1;
                        moments.baked()
                    }
                };
                (probe, baked)
            })
            .collect()
    }

    /// Gather every probe of the brick over its answered rays, and file the
    /// probes with their depth-tile candidates under `input`.
    fn evaluate(
        &self,
        members: &[u32],
        resolved: &ResolvedBrick,
        input: &[u8; 32],
        control: &BakeControl,
    ) -> Vec<(usize, BakedProbe)> {
        let (_, per) = self.records.rays_per_sample();
        let mut nth_valid = 0;
        let mut stored = Vec::with_capacity(members.len());
        let baked = members
            .iter()
            .map(|&probe| {
                let probe = probe as usize;
                if self.layout.validity[probe] == 0 {
                    stored.push(StoredProbe::Invalid);
                    control.advance(UnitKind::Cached, 1);
                    return (
                        probe,
                        self.gather
                            .bake(probe, RadianceSource::Patches(self.patches)),
                    );
                }
                let source = RadianceSource::Recorded {
                    gather: self.patches,
                    hits: resolved.hits_of(nth_valid, per),
                };
                let (baked, candidate) = self.gather.bake_keeping(probe, source);
                stored.push(StoredProbe::Valid {
                    probe: StoredMoments::of(&baked),
                    candidate: candidate.map(Box::new),
                });
                control.advance(kind(&resolved.fresh, nth_valid), 1);
                nth_valid += 1;
                (probe, baked)
            })
            .collect();
        self.records.memo.put(input, &encode_brick(&stored));
        baked
    }
}

/// Valid member `nth`'s progress unit: fresh when a ray of it traced.
fn kind(fresh: &[bool], nth: usize) -> UnitKind {
    if fresh.get(nth).copied().unwrap_or(false) {
        UnitKind::Fresh
    } else {
        UnitKind::Cached
    }
}
