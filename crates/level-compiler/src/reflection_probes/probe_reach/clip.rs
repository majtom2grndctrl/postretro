// Reflection-probe clip test and clip note: whether reach changed what a primary ray reads, and a probe's count of such rays with the time its capture took.
// See: context/lib/build_pipeline.md §Build Cache (Bake fidelity) · resource_management.md §5.2

use std::time::Duration;

use glam::Vec3;

use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::shading::CaptureScene;

impl CaptureScene<'_> {
    /// Whether a primary ray from `origin` along unit `direction` that read
    /// a miss under `exclusion` clipped: its probe's reach is clipped, and a
    /// face (its probe's transparent faces absent) lies past that reach on
    /// it, so a full-reach capture reads something else there. Within reach
    /// the clipped trace is the full one, so a ray that reads anything but a
    /// miss reads what full reach reads (`resource_management.md` §5.2).
    /// Only the Build Summary reads the answer; no outcome depends on it.
    ///
    /// Every miss at a clipped reach asks, so the question must cost little
    /// beside the capture. A miss that escapes the level meets nothing past
    /// reach either, and on an open map most misses do: an any-hit query
    /// over the span past reach answers those at the level's bounds,
    /// without walking back through the boxes the bounded trace crossed.
    pub(crate) fn clips_ray(
        &self,
        origin: Vec3,
        direction: Vec3,
        exclusion: &ProbeExclusion<'_>,
    ) -> bool {
        let reach = exclusion.reach().metres();
        reach < self.max_distance
            && self.tracer.any_hit(
                origin,
                direction,
                reach,
                self.max_distance,
                exclusion.transparent_mask(),
            )
    }
}

/// What a probe's capture clipped: its primary rays that clipped, of all
/// it shaded, and the time its rows took, summed over workers. An entry
/// keeps it, so a served probe reports as its capture did. A note, never a
/// key input: an edit past reach that changes whether a miss meets
/// anything there leaves a served entry's count until it re-captures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::reflection_probes) struct ClipNote {
    pub(in crate::reflection_probes) clipped: u64,
    pub(in crate::reflection_probes) rays: u64,
    pub(in crate::reflection_probes) time: Duration,
}

impl ClipNote {
    /// Bytes [`Self::write`] takes.
    pub(in crate::reflection_probes) const BYTES: usize = 3 * 8;

    /// Whether the probe is approximate: at least one primary ray clipped.
    pub(in crate::reflection_probes) fn is_approximate(&self) -> bool {
        self.clipped > 0
    }

    /// The share of its primary rays that clipped.
    pub(in crate::reflection_probes) fn share(&self) -> f64 {
        if self.rays == 0 {
            0.0
        } else {
            self.clipped as f64 / self.rays as f64
        }
    }

    /// Its projected full-reach capture time: its time ÷ (1 − the share
    /// clipped). A clipped ray shades nothing, and at full reach each would
    /// cost what a ray that read a surface cost on average; the misses'
    /// traces make it an overestimate. `None` when every ray clipped.
    pub(in crate::reflection_probes) fn projected_full(&self) -> Option<Duration> {
        let kept = self
            .rays
            .checked_sub(self.clipped)
            .filter(|&kept| kept > 0)?;
        Some(self.time.mul_f64(self.rays as f64 / kept as f64))
    }

    pub(in crate::reflection_probes) fn write(&self, out: &mut Vec<u8>) {
        let nanos = u64::try_from(self.time.as_nanos()).unwrap_or(u64::MAX);
        for value in [self.clipped, self.rays, nanos] {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }

    /// `None` for bytes no [`Self::write`] wrote.
    pub(in crate::reflection_probes) fn read(bytes: &[u8]) -> Option<Self> {
        let word = |at: usize| {
            bytes
                .get(at..at + 8)
                .map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")))
        };
        let (clipped, rays, nanos) = (word(0)?, word(8)?, word(16)?);
        (bytes.len() == Self::BYTES && clipped <= rays).then_some(Self {
            clipped,
            rays,
            time: Duration::from_nanos(nanos),
        })
    }
}

/// One interior texel as a test reads it, per supersample in capture
/// order: how far the surface it read lies (0 for a miss), and whether it
/// clipped.
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(in crate::reflection_probes) struct TexelNote {
    pub(in crate::reflection_probes) reads: [f32; 4],
    pub(in crate::reflection_probes) clipped: [bool; 4],
}

/// A build's texel notes and effective reaches, per probe in placement
/// order; a served probe's notes are empty.
#[cfg(test)]
#[derive(Debug, Clone, Default)]
pub(crate) struct TexelNotes {
    pub(in crate::reflection_probes) reach: Vec<super::ProbeReach>,
    pub(in crate::reflection_probes) notes: Vec<Vec<TexelNote>>,
}

#[cfg(test)]
thread_local! {
    static TEXEL_NOTES: std::cell::RefCell<Option<TexelNotes>> = const { std::cell::RefCell::new(None) };
}

/// File the probe stage's texel notes on this thread, for a test that runs
/// the pipeline in process to read back with [`take_texel_notes`].
#[cfg(test)]
pub(crate) fn file_texel_notes(notes: TexelNotes) {
    TEXEL_NOTES.with(|slot| *slot.borrow_mut() = Some(notes));
}

/// The texel notes the last pipeline run on this thread filed.
#[cfg(test)]
pub(crate) fn take_texel_notes() -> Option<TexelNotes> {
    TEXEL_NOTES.with(|slot| slot.borrow_mut().take())
}
