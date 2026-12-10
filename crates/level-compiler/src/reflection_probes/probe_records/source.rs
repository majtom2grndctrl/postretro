// Reflection-probe outcome sources: a capture row's primary-ray outcomes rebuilt from a probe's records, or traced, each recorded when the probe writes records.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)

use glam::Vec3;

use super::record::{RecordRow, RowRecords};
use super::resolve::ProbeResolver;
use crate::reflection_probes::capture::OutcomeSource;
use crate::reflection_probes::capture_exclusion::{ProbeExclusion, RayOutcome};
use crate::reflection_probes::shading::CaptureScene;

/// What a row's source did beside its outcomes: the rays it traced, by
/// index in capture order, and the records it wrote.
#[derive(Debug, Default)]
pub(in crate::reflection_probes) struct RowWork {
    pub(in crate::reflection_probes) traced: Vec<u32>,
    pub(in crate::reflection_probes) records: Option<RowRecords>,
}

/// Every ray traced, each recorded: a whole capture that writes records.
pub(in crate::reflection_probes) struct Recording {
    pub(in crate::reflection_probes) records: RowRecords,
}

impl OutcomeSource for Recording {
    fn outcome(
        &mut self,
        scene: &CaptureScene<'_>,
        exclusion: &ProbeExclusion<'_>,
        _: u32,
        origin: Vec3,
        direction: Vec3,
    ) -> anyhow::Result<(RayOutcome, bool)> {
        let outcome = scene.trace(origin, direction, exclusion);
        self.records
            .push(&scene.tracer, scene.brushes.volumes, &outcome);
        Ok((outcome, true))
    }
}

/// A row's outcomes from its records: each rebuilt from its record, except
/// the rays its judgement re-traces and any whose record does not resolve.
pub(in crate::reflection_probes) struct Recorded<'a> {
    resolver: &'a ProbeResolver<'a>,
    row: RecordRow<'a>,
    /// The first ray of the row, in capture order.
    base: u32,
    /// Rays to trace again, by index in capture order, ascending.
    retrace: &'a [u32],
    work: RowWork,
}

impl<'a> Recorded<'a> {
    pub(in crate::reflection_probes) fn new(
        resolver: &'a ProbeResolver<'a>,
        row: RecordRow<'a>,
        base: u32,
        retrace: &'a [u32],
        record: bool,
    ) -> Self {
        Self {
            resolver,
            row,
            base,
            retrace,
            work: RowWork {
                traced: Vec::new(),
                records: record.then(RowRecords::default),
            },
        }
    }

    pub(in crate::reflection_probes) fn finish(self) -> RowWork {
        self.work
    }
}

impl OutcomeSource for Recorded<'_> {
    fn outcome(
        &mut self,
        scene: &CaptureScene<'_>,
        exclusion: &ProbeExclusion<'_>,
        ray: u32,
        origin: Vec3,
        direction: Vec3,
    ) -> anyhow::Result<(RayOutcome, bool)> {
        let record = self.row.next(ray);
        let index = self.base + ray;
        let rebuilt = if self.retrace.binary_search(&index).is_ok() {
            None
        } else {
            self.resolver
                .rebuild(scene, exclusion, record, origin, direction)
        };
        let (outcome, traced) = match rebuilt {
            Some(outcome) => (outcome, false),
            None => {
                self.work.traced.push(index);
                (scene.trace(origin, direction, exclusion), true)
            }
        };
        if let Some(records) = &mut self.work.records {
            records.push(&scene.tracer, scene.brushes.volumes, &outcome);
        }
        Ok((outcome, traced))
    }
}
