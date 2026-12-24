//! The settle chokepoint: whether every streamed resource holds what a level
//! entry's first frame draws from the presented pose.
//! See: context/lib/boot_sequence.md §1 · context/lib/rendering_pipeline.md §4

use postretro_visibility::VisibleCells;

use super::LevelStreaming;
use crate::session::sh_residency::ShStreamingSession;
use crate::streaming::request::{PerResource, StreamResource};

/// One streamed resource's answer for the settle pose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResourceSettle {
    /// The level has no session for this resource, or it declined.
    NotStreamed,
    /// A session exists but has not derived demand from a view yet. An empty
    /// target set here means "not yet asked", never "nothing to hold".
    NotAsked,
    /// This many settle-set units (SH clusters, lightmap blocks, probe-class
    /// records) are not yet usable.
    Unsettled(usize),
    Settled,
}

impl ResourceSettle {
    /// `session` is `None` when the resource does not stream; otherwise it
    /// carries the session's unsettled count, itself `None` before the
    /// session's first demand update.
    pub(crate) fn of(session: Option<Option<usize>>) -> Self {
        match session {
            None => Self::NotStreamed,
            Some(None) => Self::NotAsked,
            Some(Some(0)) => Self::Settled,
            Some(Some(count)) => Self::Unsettled(count),
        }
    }

    pub(crate) fn is_settled(self) -> bool {
        matches!(self, Self::NotStreamed | Self::Settled)
    }

    /// Units still missing, for the timeout warning; a resource never asked
    /// reports as such rather than as zero.
    pub(crate) fn describe(self) -> String {
        match self {
            Self::NotStreamed => "not streamed".into(),
            Self::NotAsked => "not yet asked".into(),
            Self::Unsettled(count) => format!("{count} unsettled"),
            Self::Settled => "settled".into(),
        }
    }
}

/// Every streamed resource's answer, indexed by [`StreamResource`]; the level
/// may be revealed once each is settled or does not stream.
pub(crate) type SettleReport = PerResource<ResourceSettle>;

impl SettleReport {
    pub(crate) fn settled(self) -> bool {
        self.0.iter().all(|answer| answer.is_settled())
    }

    /// Every resource's answer, for the timeout warning: `SH 3 unsettled,
    /// lightmap settled, probe not streamed`.
    pub(crate) fn describe(&self) -> String {
        self.iter()
            .map(|(resource, answer)| format!("{} {}", resource_name(resource), answer.describe()))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// A resource's short name in settle lines.
pub(crate) const fn resource_name(resource: StreamResource) -> &'static str {
    match resource {
        StreamResource::Sh => "SH",
        StreamResource::LightmapBlock => "lightmap",
        StreamResource::ReflectionProbe => "probe",
    }
}

/// How many units each streamed resource's settle set holds, usable or not:
/// what the Settling log's peaks read. `None` for a resource that does not
/// stream or has not derived demand from a view yet.
pub(crate) type SettleSetSize = PerResource<Option<usize>>;

/// The cells of `mirror_cells` (the mirror's drawable visible cells) that
/// `main` does not draw: what only the planar mirror adds to the frame's
/// drawn set. Empty when `main` draws all.
pub(crate) fn mirror_only_cells<'a>(
    main: &'a VisibleCells,
    mirror_cells: &'a [u32],
) -> impl Iterator<Item = u32> + 'a {
    mirror_cells.iter().copied().filter(move |cell| match main {
        // Ascending: the walk's and the fallbacks' sets both are.
        VisibleCells::Culled(cells) => cells.binary_search(cell).is_err(),
        VisibleCells::DrawAll => false,
    })
}

impl crate::session::Session {
    /// The settle set's size per resource, from the same demand
    /// [`Self::settle_report`] reads.
    pub(crate) fn settle_set_size(&self) -> SettleSetSize {
        PerResource::from_fn(|resource| match resource {
            StreamResource::Sh => self
                .sh_streaming
                .as_ref()
                .and_then(|streaming| streaming.settle_set_targets()),
            StreamResource::LightmapBlock => self
                .level_streaming
                .lightmap()
                .and_then(|lightmap| lightmap.settle_set_blocks()),
            StreamResource::ReflectionProbe => self.level_streaming.probe_settle_set_size(),
        })
    }

    /// The held pose's lightmap blocks that only the planar mirror draws and
    /// the camera cell's baked set does not hold: blocks of the cells in
    /// `mirror_cells`, the mirror's drawable visible cells, that `main` does
    /// not draw, outside the baked set and the pins. `None` when the level's lightmap does not stream or has not
    /// derived demand yet. Read after a Settling frame's streaming step, so
    /// the baked set is the held pose's. Allocates nothing.
    pub(crate) fn mirror_only_lightmap_blocks(
        &self,
        main: &VisibleCells,
        mirror_cells: &[u32],
    ) -> Option<usize> {
        self.level_streaming
            .lightmap()?
            .blocks_outside_camera_set(mirror_only_cells(main, mirror_cells))
    }

    /// Lightmap blocks the latest frame drew while not installed; `None`
    /// when the level's lightmap does not stream. Read after the reveal
    /// frame's drain, it is that frame's misses.
    pub(crate) fn last_frame_lightmap_misses(&self) -> Option<u32> {
        self.level_streaming
            .lightmap()
            .map(|lightmap| lightmap.last_frame_drawn_not_resident())
    }

    /// SH clusters the latest frame drew while not Sampleable; `None` when
    /// the level's SH does not stream.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn last_frame_sh_misses(&self) -> Option<u32> {
        self.sh_streaming
            .as_ref()
            .map(crate::session::sh_residency::ShStreamingSession::last_frame_drawn_not_resident)
    }

    /// The SH write stream after the latest frame's drain; `None` when the
    /// level's SH does not stream.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn last_frame_sh_stream_facts(
        &self,
    ) -> Option<crate::sh_streaming::controller::ShStreamFacts> {
        self.sh_streaming
            .as_ref()
            .map(crate::session::sh_residency::ShStreamingSession::stream_facts)
    }

    /// [`LevelStreaming::settle_report`] over the session's own streaming.
    pub(crate) fn settle_report(&self) -> SettleReport {
        self.level_streaming
            .settle_report(self.sh_streaming.as_ref())
    }
}

impl LevelStreaming {
    /// The one settle chokepoint. Asks each streamed resource whether the
    /// settle pose's set is usable: SH clusters Sampleable, lightmap blocks
    /// and reflection probes installed. Call only after the level's sessions
    /// exist (install or a streaming step creates them), so a missing session
    /// means the resource does not stream. `sh` is the host's SH session.
    pub(crate) fn settle_report(&self, sh: Option<&ShStreamingSession>) -> SettleReport {
        PerResource::from_fn(|resource| match resource {
            StreamResource::Sh => {
                ResourceSettle::of(sh.map(|streaming| streaming.unsettled_targets()))
            }
            StreamResource::LightmapBlock => {
                ResourceSettle::of(self.lightmap().map(|lightmap| lightmap.unsettled_blocks()))
            }
            StreamResource::ReflectionProbe => self.probe_settle(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(sh: ResourceSettle, lightmap: ResourceSettle, probe: ResourceSettle) -> SettleReport {
        PerResource([sh, lightmap, probe])
    }

    #[test]
    fn settle_check_answers_settled_when_no_resource_streams() {
        let report = PerResource::from_fn(|_| ResourceSettle::of(None));
        assert!(report.settled());
    }

    // An empty target list before the first demand update is "not yet
    // asked", whatever the session would count.
    #[test]
    fn settle_check_refuses_before_first_settle_pose_update() {
        for answers in [
            [Some(None), None, None],
            [None, Some(None), None],
            [Some(None), Some(Some(0)), None],
            [None, None, Some(None)],
        ] {
            let report = PerResource(answers.map(ResourceSettle::of));
            assert!(!report.settled(), "{report:?}");
        }
    }

    #[test]
    fn settle_check_needs_every_streamed_resource_settled() {
        let settled = report(
            ResourceSettle::of(Some(Some(0))),
            ResourceSettle::of(None),
            ResourceSettle::of(None),
        );
        assert!(settled.settled());
        let lightmap_pending = report(
            ResourceSettle::of(Some(Some(0))),
            ResourceSettle::of(Some(Some(3))),
            ResourceSettle::of(None),
        );
        assert!(!lightmap_pending.settled());
        assert_eq!(
            lightmap_pending[StreamResource::LightmapBlock].describe(),
            "3 unsettled"
        );
        let probe_pending = report(
            ResourceSettle::Settled,
            ResourceSettle::Settled,
            ResourceSettle::Unsettled(2),
        );
        assert!(!probe_pending.settled());
    }

    // The timeout line names every resource, in the fixed resource order.
    #[test]
    fn the_settle_description_names_every_resource() {
        let report = report(
            ResourceSettle::Unsettled(3),
            ResourceSettle::Settled,
            ResourceSettle::NotStreamed,
        );
        assert_eq!(
            report.describe(),
            "SH 3 unsettled, lightmap settled, probe not streamed"
        );
    }
}
