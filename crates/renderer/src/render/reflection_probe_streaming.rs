// Renderer entry points for streamed reflection probes: the per-frame drain, its batch checked whole before any slot moves, and what it landed.
// See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency) · context/lib/resource_management.md §5.3

mod install_job;
mod landing;

use std::fmt;

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbeRecord};
use postretro_level_loader::{DrainBounds, ProbeLeft};
use postretro_render_cpu::reflection_probe_pool::ProbeInstallMode;

use super::Renderer;
use super::level_resource_set::{LevelResourceSet, LevelSetId, LevelSetMiss, StreamingLevelSet};
use super::reflection_probe_resources::ReflectionProbeResources;
use super::uploads::stream_landing::LandingPolicy;
pub(crate) use landing::ProbeStream;

/// One frame's probe drain for the pools of the built set `set`, published or
/// not: per class, the probes to evict and the probes to install with their
/// read tiles; no class when the frame plans nothing.
#[derive(Debug, Clone)]
pub struct ReflectionProbeDrainBatch {
    pub set: LevelSetId,
    /// This frame's: what starts the fade of the probes this drain lands,
    /// never of those it only asks for. `Settled` while settling or
    /// before the load commits, `Play` at the frame's scene clock in play.
    pub mode: ProbeInstallMode,
    /// How many ready batches the drain lands: one in play, every one
    /// lifted, and beside the running level's drain the one it left.
    pub bounds: DrainBounds<ProbeLeft>,
    pub classes: Vec<ReflectionProbeClassDrain>,
}

/// One class pool's share of a drain: evictions first, then installs.
#[derive(Debug, Clone)]
pub struct ReflectionProbeClassDrain {
    pub class: ReflectionProbeClass,
    pub evict: Vec<u32>,
    pub installs: Vec<ReflectionProbeInstall>,
}

/// One probe's whole record in one class: its table record, its colour
/// chain and its distance tile, exactly as section 54 stores them.
#[derive(Clone)]
pub struct ReflectionProbeInstall {
    pub probe: u32,
    pub record: ReflectionProbeRecord,
    pub colour: Vec<u8>,
    pub distance: Vec<u8>,
}

impl fmt::Debug for ReflectionProbeInstall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReflectionProbeInstall")
            .field("probe", &self.probe)
            .field("colour_bytes", &self.colour.len())
            .field("distance_bytes", &self.distance.len())
            .finish_non_exhaustive()
    }
}

/// What a drain took of its own batch: installs and evictions asked for, to
/// land in a later drain, and installs no free slot took (the controller's
/// plan never asks for one; a nonzero list means the two disagree, and the
/// controller takes them back).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReflectionProbeDrainOutcome {
    pub installed: usize,
    pub evicted: usize,
    pub refused: Vec<(ReflectionProbeClass, u32)>,
}

/// One install whose batch landed in a drain: its tiles and row are in its
/// slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReflectionProbeLanded {
    pub class: ReflectionProbeClass,
    pub probe: u32,
    /// Whether this landing wrote the probe's map entry, so frames from here
    /// on draw it. `false` for a probe that left its slot since it was
    /// asked for.
    pub shown: bool,
}

/// One drain's answer: its own batch's, and what it landed of earlier ones.
/// The two are apart, so a refused batch never hides a landing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflectionProbeDrainReport {
    pub outcome: Result<ReflectionProbeDrainOutcome, ReflectionProbeDrainError>,
    /// Every install of each batch this drain landed, in request order.
    pub landed: Vec<ReflectionProbeLanded>,
}

impl ReflectionProbeDrainReport {
    fn refused(error: ReflectionProbeDrainError) -> Self {
        Self {
            outcome: Err(error),
            landed: Vec::new(),
        }
    }
}

/// A probe batch's build failed, or the stream thread is gone. Fatal: no
/// probe lands after it, so there is nothing to roll back to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflectionProbeStreamFailed(pub String);

impl fmt::Display for ReflectionProbeStreamFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "reflection probe stream: {}", self.0)
    }
}

impl std::error::Error for ReflectionProbeStreamFailed {}

/// A batch the renderer refused whole: none of it was placed, and no pool,
/// slot, map entry or tile changed for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReflectionProbeDrainError {
    /// The batch's set holds no streamed probe pools (none, or all-resident).
    NotStreaming,
    /// No built set holds the batch's key: it was released, or never built.
    /// Says nothing of whether its level streams.
    UnknownSet(LevelSetId),
    /// The batch broke the drain contract: a probe past the level or outside
    /// the class, a class or an install twice, an install that already has a
    /// slot, or tile bytes of the wrong length.
    InvalidBatch(String),
}

impl fmt::Display for ReflectionProbeDrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStreaming => write!(f, "the level set does not stream reflection probes"),
            Self::UnknownSet(set) => write!(f, "no built level set holds {set:?}"),
            Self::InvalidBatch(reason) => write!(f, "invalid reflection probe drain: {reason}"),
        }
    }
}

impl std::error::Error for ReflectionProbeDrainError {}

impl ReflectionProbeResources {
    fn check_drain(
        &self,
        classes: &[ReflectionProbeClassDrain],
    ) -> Result<(), ReflectionProbeDrainError> {
        let invalid = |reason: String| Err(ReflectionProbeDrainError::InvalidBatch(reason));
        for (index, drain) in classes.iter().enumerate() {
            let class = drain.class;
            if classes[..index].iter().any(|other| other.class == class) {
                return invalid(format!("the {class} pool appears twice"));
            }
            let pool = self.class(class);
            let probe_count = pool.slots().entries().len();
            if let Some(probe) = drain
                .evict
                .iter()
                .chain(drain.installs.iter().map(|install| &install.probe))
                .find(|&&probe| probe as usize >= probe_count)
            {
                return invalid(format!(
                    "{class} probe {probe} is past the {probe_count} probes"
                ));
            }
            if drain.installs.is_empty() {
                continue;
            }
            let (chain, distance) = pool.tile_bytes();
            if chain == 0 {
                return invalid(format!("the {class} pool holds no slot"));
            }
            for (at, install) in drain.installs.iter().enumerate() {
                let probe = install.probe;
                if drain.installs[..at]
                    .iter()
                    .any(|other| other.probe == probe)
                {
                    return invalid(format!("{class} probe {probe} installs twice"));
                }
                if pool.slots().given_slot(probe).is_some() && !drain.evict.contains(&probe) {
                    return invalid(format!("{class} probe {probe} already has a slot"));
                }
                if install.colour.len() != chain || install.distance.len() != distance {
                    return invalid(format!(
                        "{class} probe {probe} carries {} colour and {} distance bytes; its \
                         pool's tiles are {chain} and {distance}",
                        install.colour.len(),
                        install.distance.len()
                    ));
                }
            }
        }
        Ok(())
    }
}

impl Renderer {
    /// Execute one probe drain against the streamed pools of `batch.set`,
    /// published or not. Call once every frame, with a batch or with none to
    /// plan, after the streaming step and before the frame records its
    /// passes: each call lands what earlier ones asked for, with this frame's
    /// `batch.mode`, so the frame samples it. This drain's own batch is asked
    /// for and lands in a later one. A batch whose set is gone, or one that
    /// breaks the contract, changes nothing.
    pub fn drain_reflection_probe_residency(
        &mut self,
        batch: ReflectionProbeDrainBatch,
    ) -> Result<ReflectionProbeDrainReport, ReflectionProbeStreamFailed> {
        let Self {
            device,
            queue,
            full,
            streaming_spend,
            ..
        } = self;
        let set = batch.set;
        let Some(StreamingLevelSet {
            level,
            stream_thread,
            ..
        }) = full.as_mut().and_then(|full| full.streaming_level_set(set))
        else {
            return Ok(ReflectionProbeDrainReport::refused(
                ReflectionProbeDrainError::UnknownSet(set),
            ));
        };
        let LevelResourceSet {
            lane_rank,
            reflection_probes,
            ..
        } = level;
        let Some(probes) = reflection_probes.as_mut() else {
            return Ok(ReflectionProbeDrainReport::refused(
                ReflectionProbeDrainError::NotStreaming,
            ));
        };
        // What the drain makes lives as long as the set, published or not.
        let _lifetime = postretro_memory::lifetime(set.lifetime());
        probes.attach_stream(device, stream_thread, lane_rank);
        let running = !matches!(batch.bounds, DrainBounds::Left(_));
        let installs = batch.classes.iter().map(|class| class.installs.len()).sum();
        let drained = probes.drain(device, queue, batch);
        if running {
            streaming_spend.record_probe_gpu(probes.landed_batch(), installs);
        }
        drained
    }

    /// Land every probe batch of `set` before the drain that asks for it
    /// returns: capture's synchronous path. Play lands one a drain and never
    /// waits.
    pub fn land_reflection_probes_synchronously(
        &mut self,
        set: LevelSetId,
    ) -> Result<(), LevelSetMiss> {
        self.streamed_probes(set)?
            .set_stream_landing_policy(LandingPolicy::Synchronous);
        Ok(())
    }

    /// Drop every probe batch of `set` that is out, so none lands: its
    /// level's probe streaming declined, and drains no more. What has landed
    /// keeps drawing from its own tiles.
    pub fn drop_reflection_probe_batches(&mut self, set: LevelSetId) -> Result<(), LevelSetMiss> {
        self.streamed_probes(set)?.drop_stream_requests();
        Ok(())
    }

    fn streamed_probes(
        &mut self,
        set: LevelSetId,
    ) -> Result<&mut ReflectionProbeResources, LevelSetMiss> {
        self.level_set_mut(set)?
            .reflection_probes
            .as_mut()
            .filter(|probes| probes.is_streamed())
            .ok_or(LevelSetMiss::NotStreaming(set))
    }
}

#[cfg(test)]
mod stream_tests;
