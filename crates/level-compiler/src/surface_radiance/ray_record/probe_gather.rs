// The probe gather driven by ray records: one work item per probe brick, each probe gathered over its hits.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use rayon::prelude::*;

use super::session::RecordSession;
use crate::bake_control::BakeControl;
use crate::sh_bake::{BakedProbe, ProbeGather, ProbeGridLayout, RadianceSource, RaytracingCtx};
use crate::surface_radiance::PatchGather;

/// Every probe of `layout` gathered through `gather`, brick by brick: a
/// valid probe over the hits its records re-evaluate to or its rays trace,
/// an invalid one over none. Each brick takes a governor permit; each probe
/// advances progress by one, fresh when one of its rays traced, as the
/// traced gather does. Returns the probes
/// in grid order, each exactly as the traced gather bakes it.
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
    let gathered: Vec<Vec<(usize, BakedProbe)>> = (0..records.probe_items())
        .into_par_iter()
        .map(|item| {
            let _permit = control.governor().enter();
            let mut baked = Vec::new();
            records.probe_pass(ctx, layout, item, &mut |probe, hits, kind| {
                let source = match hits {
                    Some(hits) => RadianceSource::Recorded {
                        gather: patches,
                        hits,
                    },
                    None => RadianceSource::Patches(patches),
                };
                baked.push((probe, gather.bake(probe, source)));
                control.advance(kind, 1);
            });
            baked
        })
        .collect();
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
