// Reflection-probe capture reach: how far a probe's primary rays read at bake fidelity `low`, from the author's metres and the probe's own box.
// See: context/lib/build_pipeline.md §Build Cache (Bake fidelity) · resource_management.md §5.2
//
// IP fence (owner, binding): effective reach depends only on the author
// value and the probe's own box from its capture point. No camera, player
// or runtime state enters it, and only the compiler clips, at `low`.

mod clip;
mod high_first;
mod scope;
mod summary;

pub(super) use clip::ClipNote;
#[cfg(test)]
pub(super) use clip::TexelNote;
#[cfg(test)]
pub(crate) use clip::{TexelNotes, file_texel_notes, take_texel_notes};
pub(super) use scope::{GeometryScope, TriangleSet, reach_share, shadow_boxes, with_shadow};
pub(crate) use summary::ReachReport;

use glam::DVec3;

use crate::bake_fidelity::{BakeFidelity, BakeMode};

use super::placement::PlacedProbe;

/// `--reflection-probe-reach` as the bake mode resolves it: the probe
/// stage's reach input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CaptureReach {
    /// `high`, `--release`, or reach 0 at `low`: every primary ray reads as
    /// far as the level goes.
    Full,
    /// `low` without the flag: twice each probe's box corner.
    TwiceBoxCorner,
    /// `low` with the flag: the author's metres, never under a probe's box
    /// corner.
    AtLeast(f32),
}

impl CaptureReach {
    pub(crate) const FLAG: &'static str = "--reflection-probe-reach";

    /// The reach a build in `mode` captures at, from the flag's `metres`
    /// (`None` when absent). Only `low` clips; reach 0 means full reach.
    pub(crate) fn of(mode: BakeMode, metres: Option<f32>) -> Self {
        match (mode.fidelity(), metres) {
            (BakeFidelity::High, _) => Self::Full,
            (BakeFidelity::Low, None) => Self::TwiceBoxCorner,
            (BakeFidelity::Low, Some(0.0)) => Self::Full,
            (BakeFidelity::Low, Some(metres)) => Self::AtLeast(metres),
        }
    }

    /// The flag's value as metres: a finite number, 0 or more.
    pub(crate) fn parse_metres(value: &str) -> anyhow::Result<f32> {
        value
            .parse::<f32>()
            .ok()
            .filter(|metres| metres.is_finite() && *metres >= 0.0)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "{} must be a distance in metres, 0 or more (0 is full reach), got `{value}`",
                    Self::FLAG
                )
            })
    }

    /// Whether any probe can clip: `low` at a reach other than 0.
    pub(crate) fn clips(self) -> bool {
        self != Self::Full
    }

    /// `probe`'s effective reach when no primary ray is longer than
    /// `max_distance`: full when it reaches that far, so it keys and
    /// captures as `high` does.
    pub(crate) fn effective(self, probe: &PlacedProbe, max_distance: f32) -> ProbeReach {
        let corner = box_corner(probe);
        let metres = match self {
            Self::Full => return ProbeReach::Full,
            Self::TwiceBoxCorner => 2.0 * corner,
            Self::AtLeast(metres) => metres.max(corner),
        };
        if metres >= max_distance {
            ProbeReach::Full
        } else {
            ProbeReach::Clipped(metres)
        }
    }
}

/// How far one probe's primary rays read.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ProbeReach {
    /// As far as the level goes: `high`'s capture.
    Full,
    /// This many metres from the capture point; past it the static world is
    /// absent to primary rays.
    Clipped(f32),
}

impl ProbeReach {
    /// How far a primary ray reads: infinite at full reach.
    pub(crate) fn metres(self) -> f32 {
        match self {
            Self::Full => f32::INFINITY,
            Self::Clipped(metres) => metres,
        }
    }

    pub(crate) fn clips(self) -> bool {
        matches!(self, Self::Clipped(_))
    }
}

/// The farthest corner of `probe`'s projection box from its capture point:
/// the distance a reach never falls under, so the room a probe projects
/// stays whole.
pub(crate) fn box_corner(probe: &PlacedProbe) -> f32 {
    let point = DVec3::from_array(probe.capture_point.map(f64::from));
    let (min, max) = (probe.box_min.map(f64::from), probe.box_max.map(f64::from));
    let farthest = DVec3::new(
        (point.x - min[0]).abs().max((max[0] - point.x).abs()),
        (point.y - min[1]).abs().max((max[1] - point.y).abs()),
        (point.z - min[2]).abs().max((max[2] - point.z).abs()),
    );
    // Rounded up, so no point of the box lies past it.
    (farthest.length() as f32).next_up()
}
