// The install fade: how a probe installed in play ramps its faces' whole reflection stack from 0 to 1 over an engine-owned duration, read from its map entry's install time and the scene clock.
// See: context/lib/rendering_pipeline.md §7.3a (Probe streaming) · context/lib/boot_sequence.md §1

use super::slots::{PROBE_SLOT_RESIDENT, ProbeSlotEntry};

/// Seconds of scene clock a probe installed in play takes to reach full
/// weight: 15 frames at 60 Hz, several frames, short enough that a
/// teleport's fade-in reads as arrival, not lag.
pub const REFLECTION_PROBE_FADE_SECONDS: f32 = 0.25;
/// The fade's slope, 1 / [`REFLECTION_PROBE_FADE_SECONDS`]: exactly 4, so
/// the weight is exactly 1 at the duration. `reflection_probe_slot.wgsl`
/// carries the same literal.
pub const REFLECTION_PROBE_FADE_RATE: f32 = 1.0 / REFLECTION_PROBE_FADE_SECONDS;
/// The install time a settled install records: so far before any scene time
/// that its weight is 1 on the first frame that draws it. Finite, so no
/// backend's fast math meets an infinity.
pub const PROBE_INSTALL_SETTLED_TIME: f32 = -1.0e30;

const _: () = assert!(REFLECTION_PROBE_FADE_RATE == 4.0);

/// How an install's map entry records its start, chosen by the caller that
/// drives the pool: the drain in play, settling and all-resident install
/// otherwise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProbeInstallMode {
    /// In play: the probe fades in from weight 0 at `scene_time`, the scene
    /// clock (the frame uniforms' `time`, level-relative `script_time`) of
    /// the frame whose draws first read the install.
    Play { scene_time: f32 },
    /// Settling, a load no frame draws yet, or an all-resident load: full
    /// weight from the first frame that draws it, so probes resident before
    /// reveal never fade.
    Settled,
}

impl ProbeInstallMode {
    /// The install time the map entry records.
    pub fn install_time(self) -> f32 {
        match self {
            Self::Play { scene_time } => scene_time,
            Self::Settled => PROBE_INSTALL_SETTLED_TIME,
        }
    }
}

/// The install fade at scene time `scene_time` of a probe installed at
/// `installed`: 0 at the install time, rising linearly to exactly 1 at
/// [`REFLECTION_PROBE_FADE_SECONDS`] later, never above. It reads the install
/// time and the scene clock alone, and multiplies the reflection stack's
/// weight F, never a tile, share, sum or the capture-shadow weight.
/// Mirrors `reflection_probe_slot.wgsl`'s `reflection_probe_fade`.
pub fn probe_install_fade(installed: f32, scene_time: f32) -> f32 {
    ((scene_time - installed) * REFLECTION_PROBE_FADE_RATE).clamp(0.0, 1.0)
}

/// The install fade the vertex stage passes for level probe `probe`: its
/// entry's fade while resident, else 0 (no reflection stack). Read from the
/// face's binding through the flat map, never a position. Mirrors
/// `reflection_probe_slot.wgsl`'s `reflection_probe_fade`.
pub fn resolve_probe_fade(map: &[ProbeSlotEntry], probe: u32, scene_time: f32) -> f32 {
    match map.get(probe as usize) {
        Some(entry) if entry.slot & PROBE_SLOT_RESIDENT != 0 => {
            probe_install_fade(entry.installed, scene_time)
        }
        _ => 0.0,
    }
}

#[cfg(test)]
#[path = "fade_tests.rs"]
mod tests;
