// Renderer entry point for streamed reflection probes: one drain's evictions and installs per class pool, checked whole before any write.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency) · context/lib/resource_management.md §5.3

use std::fmt;

use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbeRecord};
use postretro_render_cpu::reflection_probe_pool::ProbeInstallMode;

use super::Renderer;
use super::level_resource_set::LevelSetId;
use super::queue_writes::QueueWrites;
use super::reflection_probe_resources::{ProbeRecordTiles, ReflectionProbeResources};

/// One drain's probe work for the active level's pools: per class, the
/// probes to evict and the probes to install with their read tiles. Planned
/// for the load `set`; the renderer refuses it for any other.
#[derive(Debug, Clone)]
pub struct ReflectionProbeDrainBatch {
    pub set: LevelSetId,
    /// The installs' fade start: `Settled` while settling, `Play` at the
    /// frame's scene clock in play.
    pub mode: ProbeInstallMode,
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

/// What a drain did: installs and evictions written, and installs no free
/// slot took (the controller's plan never asks for one; a nonzero list means
/// the two disagree, and the controller takes them back).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReflectionProbeDrainOutcome {
    pub installed: usize,
    pub evicted: usize,
    pub refused: Vec<(ReflectionProbeClass, u32)>,
}

/// A drain the renderer refused whole: no pool, slot, map entry or tile
/// changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReflectionProbeDrainError {
    /// The active level holds no streamed probe pools (none, or
    /// all-resident).
    NotStreaming,
    /// The batch was planned for another load's pools: a level change raced
    /// it. Nothing of one load is written into another's.
    StaleSet {
        batch: LevelSetId,
        active: Option<LevelSetId>,
    },
    /// The batch broke the drain contract: a probe past the level or outside
    /// the class, a class twice, or tile bytes of the wrong length.
    InvalidBatch(String),
}

impl fmt::Display for ReflectionProbeDrainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStreaming => write!(f, "the active level does not stream reflection probes"),
            Self::StaleSet { batch, active } => write!(
                f,
                "the probe drain was planned for level set {batch:?}, the active set is \
                 {active:?}"
            ),
            Self::InvalidBatch(reason) => write!(f, "invalid reflection probe drain: {reason}"),
        }
    }
}

impl std::error::Error for ReflectionProbeDrainError {}

/// A class drain's installs, as the pool reads them.
struct ReadTiles<'a>(&'a [ReflectionProbeInstall]);

impl ReadTiles<'_> {
    fn install(&self, probe: u32) -> &ReflectionProbeInstall {
        self.0
            .iter()
            .find(|install| install.probe == probe)
            .expect("the pool asks only for probes the drain installs")
    }
}

impl ProbeRecordTiles for ReadTiles<'_> {
    fn record(&self, probe: u32) -> &ReflectionProbeRecord {
        &self.install(probe).record
    }

    fn colour_chain(&self, _: ReflectionProbeClass, probe: u32) -> &[u8] {
        &self.install(probe).colour
    }

    fn distance(&self, _: ReflectionProbeClass, probe: u32) -> &[u8] {
        &self.install(probe).distance
    }
}

impl ReflectionProbeResources {
    /// Checks `batch` whole, then applies each class's evictions and installs
    /// in [`ProbeSlotMap::plan`] order: every eviction clears its entry before
    /// a slot is reused, and an install's entry is set after its tiles and
    /// row, in the same write sequence.
    ///
    /// [`ProbeSlotMap::plan`]: postretro_render_cpu::reflection_probe_pool::ProbeSlotMap::plan
    pub(crate) fn drain(
        &mut self,
        queue: &dyn QueueWrites,
        batch: &ReflectionProbeDrainBatch,
    ) -> Result<ReflectionProbeDrainOutcome, ReflectionProbeDrainError> {
        if !self.is_streamed() {
            return Err(ReflectionProbeDrainError::NotStreaming);
        }
        self.check_drain(batch)?;
        let mut outcome = ReflectionProbeDrainOutcome::default();
        for drain in &batch.classes {
            let install: Vec<u32> = drain.installs.iter().map(|install| install.probe).collect();
            let resident_before = self.class(drain.class).slots().resident();
            let written = self.reside(
                queue,
                &ReadTiles(&drain.installs),
                drain.class,
                &drain.evict,
                &install,
                batch.mode,
            );
            let resident_after = self.class(drain.class).slots().resident();
            let installed = install.len() - written.refused.len();
            outcome.installed += installed;
            outcome.evicted += resident_before + installed - resident_after;
            outcome.refused.extend(
                written
                    .refused
                    .into_iter()
                    .map(|probe| (drain.class, probe)),
            );
        }
        self.drained.installed += outcome.installed as u64;
        self.drained.evicted += outcome.evicted as u64;
        Ok(outcome)
    }

    fn check_drain(
        &self,
        batch: &ReflectionProbeDrainBatch,
    ) -> Result<(), ReflectionProbeDrainError> {
        let invalid = |reason: String| Err(ReflectionProbeDrainError::InvalidBatch(reason));
        for (index, drain) in batch.classes.iter().enumerate() {
            let class = drain.class;
            if batch.classes[..index]
                .iter()
                .any(|other| other.class == class)
            {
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
    /// Execute one probe drain against the active level's streamed pools.
    /// Call once per frame after the streaming step and before the frame
    /// records its passes, so the frame samples what this drain made
    /// resident. A batch planned for another load, or one that breaks the
    /// contract, changes nothing.
    pub fn drain_reflection_probe_residency(
        &mut self,
        batch: &ReflectionProbeDrainBatch,
    ) -> Result<ReflectionProbeDrainOutcome, ReflectionProbeDrainError> {
        let Self { queue, full, .. } = self;
        let Some(level) = full.as_mut().and_then(|full| full.level.as_mut()) else {
            return Err(ReflectionProbeDrainError::StaleSet {
                batch: batch.set,
                active: None,
            });
        };
        if level.id != batch.set {
            return Err(ReflectionProbeDrainError::StaleSet {
                batch: batch.set,
                active: Some(level.id),
            });
        }
        let Some(probes) = level.reflection_probes.as_mut() else {
            return Err(ReflectionProbeDrainError::NotStreaming);
        };
        // The frame writer, as the lightmap drain's: staged into the frame's
        // one batch in issue order, so each eviction's entry clears before
        // its slot is reused and an install's tiles and row land before its
        // entry, all ahead of the frame's own commands.
        queue.probe_writes(|| probes.drain(&*queue, batch))
    }
}
