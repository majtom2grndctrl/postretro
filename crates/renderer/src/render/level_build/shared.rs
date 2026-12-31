// One build's state, shared by its builders and its jobs on the upload
// thread: what the parts produced so far, and how the build ends, once.
// See: context/plans/done/level-load-pipeline/index.md (Staged pipeline, The commit cannot fail on level data)

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};

use super::parking::BuildPart;
use super::report::LevelBuildEventHook;
use super::{LevelBuildContext, LevelBuildError, LevelBuildEvent, LevelBuildPart};
use crate::render::gpu_create::GpuCreationCounts;
use crate::render::level_resource_set::{LevelResourceSet, LevelTextures, SamplerMaps};
use crate::render::mesh_pass::LevelModels;
use crate::render::shadow_tier::ShadowCaches;
use crate::render::smoke::SmokeLevelCollections;
use crate::render::upload_thread::{self, UploadError, UploadSubmitter};
#[cfg(test)]
use crate::render::upload_writes;

/// What one part left behind.
pub(super) enum PartDone {
    /// Its product joined the build's partial state.
    Stored,
    /// The build had already ended; the part did nothing.
    Skipped,
    /// `finish` joined the set.
    Finished(Box<LevelResourceSet>),
}

/// Where a test makes a part's settling panic
/// ([`LevelSetBuilder::panic_while_settling`]).
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettlePanic {
    /// Settling this part's stored product, before it reports.
    Stored(LevelBuildPart),
    /// Settling `finish`, after it marked the build finished and before it
    /// delivers the set.
    Finished,
}

/// A finished set on its way to the receipt.
pub(super) struct BuiltLevelSet {
    pub(super) set: Box<LevelResourceSet>,
    /// The set built its shadow tier off-main; the receipt registers it.
    pub(super) built_tier: bool,
    /// Creations the build's parts made, counted on the upload thread.
    pub(super) creations: GpuCreationCounts,
    /// The share of those its model parts made.
    pub(super) model_creations: GpuCreationCounts,
    pub(super) token: Arc<()>,
    /// Bytes the upload thread's writer held unsubmitted when the set was
    /// delivered: zero, since the build submits every write before it hands
    /// the set over.
    #[cfg(test)]
    pub(super) unsubmitted_at_delivery: u64,
}

pub(super) struct BuildShared {
    pub(super) context: LevelBuildContext,
    pub(super) submitter: Option<UploadSubmitter>,
    pub(super) state: Mutex<BuildState>,
    pub(super) result: Mutex<Option<mpsc::Sender<Result<BuiltLevelSet, LevelBuildError>>>>,
    /// The caller's progress hook, if it set one.
    pub(super) events: OnceLock<LevelBuildEventHook>,
    /// Where a test made settling panic, if it did.
    #[cfg(test)]
    pub(super) settle_panic: OnceLock<SettlePanic>,
}

/// The build's partial state: what each part produced, held with the jobs
/// (never in the renderer) until `finish` joins it.
#[derive(Default)]
pub(super) struct BuildState {
    pub(super) failed: bool,
    pub(super) finished: bool,
    pub(super) set: Option<LevelResourceSet>,
    pub(super) textures: Option<LevelTextures>,
    pub(super) models: LevelModels,
    pub(super) smoke: SmokeLevelCollections,
    pub(super) samplers: SamplerMaps,
    pub(super) creations: GpuCreationCountsSum,
    /// The share of `creations` the model parts made (cache misses).
    pub(super) model_creations: GpuCreationCountsSum,
    /// Bytes made so far of the models offered to the shared cache: the
    /// device's in the ledger, where no row names the build that made them.
    pub(super) device_model_bytes: Arc<AtomicU64>,
    /// The depth caches its geometry part will ask of the shadow tier.
    pub(super) shadow_caches: ShadowCaches,
    /// The textures and models held back so far; `None` when each queues as
    /// it comes, the default.
    pub(super) parked_assets: Option<Vec<BuildPart>>,
    /// The geometry and finish held back so far, likewise.
    pub(super) parked: Option<Vec<BuildPart>>,
}

impl BuildState {
    pub(super) fn finish_parked(&self) -> bool {
        let mut parked = self.parked.iter().flatten();
        parked.any(|part| part.part == Some(LevelBuildPart::Finish))
    }

    pub(super) fn ended(&self) -> bool {
        self.failed || self.finished
    }
}

/// Running total of the parts' creations.
#[derive(Default, Clone, Copy)]
pub(super) struct GpuCreationCountsSum(GpuCreationCounts);

impl GpuCreationCountsSum {
    pub(super) fn add(&mut self, more: GpuCreationCounts) {
        self.0.buffers += more.buffers;
        self.0.textures += more.textures;
        self.0.bind_groups += more.bind_groups;
        self.0.pipelines += more.pipelines;
    }
}

impl BuildShared {
    pub(super) fn state(&self) -> MutexGuard<'_, BuildState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hand `event` to the caller's hook, if any. A panicking hook comes back
    /// as an error for the caller to end the build with: it must never skip
    /// the build's delivery.
    pub(super) fn report(&self, event: LevelBuildEvent) -> Result<(), UploadError> {
        let Some(hook) = self.events.get() else {
            return Ok(());
        };
        let reported = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| hook(event)));
        reported.map_err(|payload| {
            UploadError::Panicked(upload_thread::panic_message(payload.as_ref()))
        })
    }

    fn deliver(&self, outcome: Result<BuiltLevelSet, LevelBuildError>) {
        let sender = self
            .result
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(sender) = sender {
            // The pending handle may be gone (a cancelled load).
            let _ = sender.send(outcome);
        }
    }

    /// End the build with `error`, once: drop every partial resource, report
    /// [`LevelBuildEvent::Failed`] (unless a cancel) and deliver the error. A
    /// build that already ended keeps its first outcome.
    pub(super) fn fail(&self, error: LevelBuildError) {
        drop(self.end(error));
    }

    /// [`Self::fail`], handing back the parts still parked, for the caller to
    /// drop where it can afford to.
    pub(super) fn end(&self, error: LevelBuildError) -> Vec<BuildPart> {
        self.end_failed(error, false)
    }

    /// A part's settling panicked on the upload thread: end the build with
    /// that panic, as [`Self::fail`]. A build a failure or cancel already
    /// ended keeps that outcome (its own path delivers it); a build its
    /// `finish` marked finished before unwinding short of delivery ends with
    /// the panic instead, and a set already delivered stays.
    pub(super) fn fail_after_settle_panic(&self, error: UploadError) {
        self.end_failed(LevelBuildError::Upload(error), true);
    }

    /// [`Self::fail`]; with `over_finish`, also ending a build `finish`
    /// marked finished whose set is not yet delivered. Only settling passes
    /// it: the upload thread alone delivers a finished build, so a finished
    /// build whose sender is still here has no delivery in flight.
    /// Returns the parts still parked, unrun.
    fn end_failed(&self, error: LevelBuildError, over_finish: bool) -> Vec<BuildPart> {
        let mut partial = {
            let mut state = self.state();
            if state.failed || (state.finished && !over_finish) {
                return Vec::new();
            }
            if state.finished
                && self
                    .result
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_none()
            {
                // The finished set was delivered: that outcome stays.
                return Vec::new();
            }
            let failed = BuildState {
                failed: true,
                creations: state.creations,
                model_creations: state.model_creations,
                ..BuildState::default()
            };
            std::mem::replace(&mut *state, failed)
        };
        let mut parked = partial.parked_assets.take().unwrap_or_default();
        parked.extend(partial.parked.take().into_iter().flatten());
        // The partial resources drop outside the lock: a main-thread cancel
        // takes it and must never wait on GPU work.
        drop(partial);
        if !matches!(error, LevelBuildError::Cancelled) {
            // The build is already failing: a hook that panics on the
            // report changes nothing about the outcome.
            let _ = self.report(LevelBuildEvent::Failed);
        }
        self.deliver(Err(error));
        parked
    }

    /// Panic when a test asked settling to panic at `at`.
    #[cfg(test)]
    fn injected_settle_panic(&self, at: Option<SettlePanic>) {
        if at.is_some() && self.settle_panic.get().copied() == at {
            panic!("injected settle panic at {at:?}");
        }
    }

    /// A part's verdict, on the upload thread after its writes were
    /// submitted and its error scopes popped.
    pub(super) fn settle(
        &self,
        part: Option<LevelBuildPart>,
        result: Result<Result<PartDone, LevelBuildError>, UploadError>,
    ) {
        match result {
            Ok(Ok(PartDone::Stored)) => {
                #[cfg(test)]
                self.injected_settle_panic(part.map(SettlePanic::Stored));
                // Read under the lock, reported outside it: the hook may take
                // its time, and a cancel must never wait on it.
                let ended = self.state().ended();
                if let Some(part) = part
                    && !ended
                    && let Err(error) = self.report(LevelBuildEvent::PartDone(part))
                {
                    self.fail(LevelBuildError::Upload(error));
                }
            }
            Ok(Ok(PartDone::Skipped)) => {}
            Ok(Ok(PartDone::Finished(set))) => {
                let (creations, model_creations) = {
                    let mut state = self.state();
                    if state.ended() {
                        return;
                    }
                    state.finished = true;
                    (state.creations.0, state.model_creations.0)
                };
                #[cfg(test)]
                self.injected_settle_panic(Some(SettlePanic::Finished));
                if let Some(part) = part
                    && let Err(error) = self.report(LevelBuildEvent::PartDone(part))
                {
                    // The set drops, outside the lock, and the build ends
                    // with the hook's panic, reporting `Failed` as a stored
                    // part's hook panic does.
                    drop(set);
                    self.end_failed(LevelBuildError::Upload(error), true);
                    return;
                }
                self.deliver(Ok(BuiltLevelSet {
                    set,
                    built_tier: self.context.shadow_tier.is_none(),
                    creations,
                    model_creations,
                    token: Arc::clone(&self.context.token),
                    #[cfg(test)]
                    unsubmitted_at_delivery: upload_writes::unsubmitted_bytes_on_this_thread(),
                }));
            }
            Ok(Err(error)) => self.fail(error),
            Err(error) => self.fail(LevelBuildError::Upload(error)),
        }
    }
}
