//! Per-frame SH drain pump: sync-proof reads, or async completion admission
//! and request submission. See: context/lib/rendering_pipeline.md §4

use anyhow::Result;
use postretro_level_loader::{PreparedShCluster, ShDrainBatch, ShStreamingMode};
use postretro_visibility::VisibleCells;

use super::super::sh_async_workers::ShWorkerResult;
use super::ShStreamingSession;
use crate::sh_streaming::controller::{OfferedShDrain, SyncReadResult, WorkerTargets};
use crate::streaming::cell_demand::DemandFrame;
#[cfg(test)]
use crate::streaming::load::LoadRank;
#[cfg(test)]
use crate::streaming::shared_drain::SharedDrain;
use crate::streaming::shared_drain::{LoadOffers, LoadShare};

/// SH's offers between the two halves of a level-scope drain.
#[derive(Debug)]
pub(in crate::session) struct PendingShDrain {
    offered: OfferedShDrain,
    /// Take and submit new read requests after admission (async mode with
    /// workers running).
    submit_requests: bool,
}

impl ShStreamingSession {
    /// The frame thread only drains completed ownership transfers and queues
    /// work. Positional I/O, hash verification and decode stay on workers.
    /// A test shim: SH as the drain's only resource, over its own issuer.
    /// Production runs the same halves through `SessionStreaming::prepare_drains`,
    /// which its own SH-only test covers.
    #[cfg(test)]
    pub(super) fn prepare_async_batch(
        &mut self,
        visible_cells: &VisibleCells,
        reach: Option<DemandFrame<'_>>,
        monotonic_seconds: f64,
    ) -> Result<ShDrainBatch> {
        let mut drain = SharedDrain::default();
        let pending = self.begin_async_drain(
            visible_cells,
            reach,
            monotonic_seconds,
            &mut drain.offers(LoadRank::Running),
        )?;
        drain.admit()?;
        self.finish_drain(pending, drain.share(LoadRank::Running))
    }

    /// First half of this frame's drain in the loaded mode: target update,
    /// reads (sync-proof) or completion admission (async), then SH's ready
    /// clusters offered to `drain`.
    ///
    /// A cluster is Sampleable from the drain whose outcome names its
    /// promotion landed, so a frame's visible misses, counted at its target
    /// update before its drain, still count it in compose on the frame that
    /// drain draws. A settling frame demands in full on every path and
    /// counts no visible miss.
    pub(in crate::session) fn begin_drain(
        &mut self,
        visible_cells: &VisibleCells,
        reach: Option<DemandFrame<'_>>,
        settling: bool,
        monotonic_seconds: f64,
        drain: &mut LoadOffers<'_>,
    ) -> Result<PendingShDrain> {
        self.set_full_demand(settling);
        match self.mode {
            ShStreamingMode::SyncProof => {
                self.update_targets(visible_cells, reach, monotonic_seconds)?;
                while matches!(self.read_one_sync()?, SyncReadResult::Prepared(_)) {}
                Ok(PendingShDrain {
                    offered: self.controller.begin_drain(false, drain)?,
                    submit_requests: false,
                })
            }
            ShStreamingMode::Async => {
                self.begin_async_drain(visible_cells, reach, monotonic_seconds, drain)
            }
            ShStreamingMode::Off => unreachable!("a loaded streaming session cannot be off"),
        }
    }

    fn begin_async_drain(
        &mut self,
        visible_cells: &VisibleCells,
        reach: Option<DemandFrame<'_>>,
        monotonic_seconds: f64,
        drain: &mut LoadOffers<'_>,
    ) -> Result<PendingShDrain> {
        self.update_targets(visible_cells, reach, monotonic_seconds)?;
        let Some(workers) = self.workers.as_ref() else {
            // Before its owner opens its reads: targets and the miss fallback
            // still publish.
            return Ok(PendingShDrain {
                offered: self.controller.begin_drain(true, drain)?,
                submit_requests: false,
            });
        };
        // Publish before admitting or submitting, so the issuer never reads a
        // cluster this frame's target update dropped. Only what changed since
        // the last publish, unless the workers' table is new.
        match self.controller.take_worker_target_changes() {
            WorkerTargets::Whole => workers.publish_targets(self.controller.target_classes()),
            WorkerTargets::Changes(changes) => workers.apply_target_changes(changes),
        }
        #[cfg(test)]
        assert_eq!(
            workers.published_targets(),
            self.controller.target_classes().collect::<Vec<_>>(),
            "the workers' table holds exactly this frame's targets"
        );
        workers
            .check()
            .map_err(|error| anyhow::anyhow!("[SH streaming] {error}"))?;
        while let Some(completion) = workers.try_completion() {
            if !self
                .controller
                .matches_completion_identity(completion.request)
            {
                continue;
            }
            let chunk = match completion.result {
                ShWorkerResult::Cancelled => {
                    self.controller
                        .admit_cancelled_request(completion.request)?;
                    continue;
                }
                ShWorkerResult::Failed(error) => {
                    // A departed queued item only releases its permit; only
                    // targeted work can earn the one warning.
                    if self.controller.admit_failed_request(completion.request)? {
                        log::warn!(
                            "[SH streaming] cluster {} read/decode failed: {error}",
                            completion.request.cluster_id
                        );
                    }
                    continue;
                }
                ShWorkerResult::Prepared(chunk, verdict) => (chunk, verdict),
            };
            // Admission drops stale or departed work and releases its permit;
            // foreign generations never reach it.
            let (chunk, verdict) = chunk;
            self.controller.admit_prepared(PreparedShCluster {
                generation: completion.request.generation,
                content_tag: completion.request.content_tag,
                chunk,
                verdict,
            })?;
        }
        // Requests are taken only after the drain, in `finish_drain`.
        Ok(PendingShDrain {
            offered: self.controller.begin_drain(true, drain)?,
            submit_requests: true,
        })
    }

    /// Second half: the batch, with SH's admitted clusters; then, with workers
    /// running, new requests are taken and submitted.
    pub(in crate::session) fn finish_drain(
        &mut self,
        pending: PendingShDrain,
        drain: LoadShare<'_>,
    ) -> Result<ShDrainBatch> {
        let batch = self.controller.finish_drain(pending.offered, drain)?;
        self.submit_requests(pending.submit_requests)?;
        Ok(batch)
    }

    /// In place of [`Self::finish_drain`] on a frame whose SH drain does not
    /// run: no batch, and the admitted clusters wait for the next drain that
    /// does. Reads go on.
    pub(in crate::session) fn park_drain(
        &mut self,
        pending: PendingShDrain,
        drain: LoadShare<'_>,
    ) -> Result<()> {
        self.controller.park_drain(drain)?;
        self.submit_requests(pending.submit_requests)
    }

    fn submit_requests(&mut self, submit: bool) -> Result<()> {
        if submit {
            let requests = self.controller.take_requests()?;
            let workers = self
                .workers
                .as_ref()
                .expect("async workers were present when the drain began");
            for request in requests {
                workers
                    .submit(request)
                    .map_err(|error| anyhow::anyhow!("[SH streaming] {error}"))?;
            }
        }
        Ok(())
    }
}
