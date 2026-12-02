// Every segment a texel's visibility sampler could trace, whatever the answers.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Compiler pipeline (step 12)

use std::cell::RefCell;

use glam::Vec3;

use super::{ProbeEarlyOut, TexelSampler, TexelSite, footprint_visibility};
use crate::lightmap_bake::soft_visibility_with;
use crate::map_data::MapLight;

/// Which tracer form a texel segment takes: a shadow ray or a clip segment
/// (`segment_clear`, lifted one `RAY_EPSILON` along it), or a lead-in
/// (`front_faces_clear`, tested over its whole length).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SegmentKind {
    Shadow,
    Clip,
    LeadIn,
}

impl TexelSampler {
    /// Visit every segment [`TexelSampler::visibility`] could trace at
    /// `site` under any answers: the whole sample set with no early-out, the
    /// clip segment and lead-in of every off-centre sample, as if every
    /// answer were clear and every texel could clip. Whatever the answers
    /// and the clip pre-pass decide, the sampler traces a subset of these,
    /// built by the same expressions, so a texel none of whose segments can
    /// meet a changed triangle keeps its visibility.
    pub(crate) fn for_each_segment(
        &self,
        light: &MapLight,
        site: &TexelSite,
        visit: impl FnMut(SegmentKind, Vec3, Vec3),
    ) {
        let visit = RefCell::new(visit);
        let recorder = |kind: SegmentKind| {
            let visit = &visit;
            move |from: Vec3, to: Vec3| {
                (visit.borrow_mut())(kind, from, to);
                true
            }
        };
        let site = TexelSite {
            may_clip: true,
            ..*site
        };
        match self {
            Self::Centre(probes) => {
                soft_visibility_with(
                    site.world_p,
                    site.normal,
                    light,
                    site.seed,
                    || *probes,
                    ProbeEarlyOut::Off,
                    recorder(SegmentKind::Shadow),
                );
            }
            Self::Footprint { footprint, .. } => {
                footprint_visibility(
                    light,
                    &site,
                    footprint,
                    recorder(SegmentKind::Shadow),
                    recorder(SegmentKind::Clip),
                    recorder(SegmentKind::LeadIn),
                    ProbeEarlyOut::Off,
                );
            }
        }
    }
}
