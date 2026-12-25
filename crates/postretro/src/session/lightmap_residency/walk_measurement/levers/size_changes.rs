//! The walk's size-change levers: how a pool grows, where a seam region lies, and how long a new generation takes.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool; Seam windows)

use postretro_render_cpu::lightmap_pool::{GrowthHold, LightmapPoolModel};

use super::lever_from_env;

/// How every run's pools grow and resize: `held`, spread across drains with
/// the level held to the swap, as the engine grows; `unheld`, held only while
/// the planning worker sizes one; or `refused`, unheld with every growth
/// refused, as the fit guard may. Unset, a pool grows inside one drain. See
/// [`parse_growth`].
pub(crate) const GROWTH_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_GROWTH";

/// Every run's seam region, `CELL:METRES`: the pools shrink to its window's
/// bound and margin as the eye's cell enters it and regrow as it leaves, or
/// with `CELL:METRES:bound` to the bound alone. It needs [`GROWTH_ENV`] at
/// `held` or `unheld`. See [`parse_region`].
pub(crate) const REGION_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_REGION";

/// Frames from the drain that asks for a generation to the one that finds it
/// created, its first layers zeroed. Unset, [`CREATION_FRAMES`]. See
/// [`parse_creation_frames`].
pub(crate) const CREATION_FRAMES_ENV: &str = "POSTRETRO_LIGHTMAP_WALK_CREATION_FRAMES";

/// The upload thread's measured time to create a pool generation and zero its
/// first layers, in frames of the engine's one drain: a growth asked for at
/// frame 141 had them zeroed by frame 144, on the stress map's far-point run
/// recorded in `context/plans/done/streaming-frame-bounds--lightmap-pool/`.
pub(crate) const CREATION_FRAMES: u64 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WalkGrowth {
    Held,
    Unheld,
    Refused,
}

impl WalkGrowth {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::Unheld => "unheld",
            Self::Refused => "refused",
        }
    }

    /// Spread `model`'s growth across drains from now on.
    pub(crate) fn apply(self, model: &mut LightmapPoolModel) {
        model.spread_growth();
        model.hold_growth(match self {
            Self::Held => GrowthHold::ThroughSwap,
            Self::Unheld | Self::Refused => GrowthHold::WhilePlanning,
        });
        model.permit_growth(self != Self::Refused);
    }
}

/// A seam region: every camera cell within `metres` of `cell`, door to door.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WalkRegion {
    pub(crate) cell: u32,
    pub(crate) metres: f32,
    /// The window's pools take no margin over its bound.
    pub(crate) at_bound: bool,
}

impl WalkRegion {
    /// As the lever spells it.
    pub(crate) fn name(self) -> String {
        let size = if self.at_bound { ":bound" } else { "" };
        format!("{}:{}{size}", self.cell, self.metres)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SizeChangeLevers {
    /// `None` grows a pool inside the drain that needs it.
    pub(crate) growth: Option<WalkGrowth>,
    /// `None` resizes no pool.
    pub(crate) region: Option<WalkRegion>,
    /// `None` is [`CREATION_FRAMES`].
    pub(crate) creation_frames: Option<u64>,
}

impl SizeChangeLevers {
    pub(crate) const UNSET: Self = Self {
        growth: None,
        region: None,
        creation_frames: None,
    };

    pub(crate) fn from_env() -> Result<Self, String> {
        Self {
            growth: lever_from_env(GROWTH_ENV, parse_growth)?,
            region: lever_from_env(REGION_ENV, parse_region)?,
            creation_frames: lever_from_env(CREATION_FRAMES_ENV, parse_creation_frames)?,
        }
        .checked()
    }

    /// A resize and a generation's delay mean nothing to a pool that grows
    /// inside one drain.
    pub(crate) fn checked(self) -> Result<Self, String> {
        let spreads = self.growth.is_some();
        if self.region.is_some()
            && !matches!(self.growth, Some(WalkGrowth::Held | WalkGrowth::Unheld))
        {
            return Err(format!("{REGION_ENV} needs {GROWTH_ENV}=held or unheld"));
        }
        if self.creation_frames.is_some() && !spreads {
            return Err(format!("{CREATION_FRAMES_ENV} needs {GROWTH_ENV}"));
        }
        Ok(self)
    }

    /// The run label's part: empty when unset, so an unset run's label is
    /// unchanged.
    pub(crate) fn label(&self) -> String {
        let growth = self
            .growth
            .map_or_else(String::new, |growth| format!(" | growth {}", growth.name()));
        let region = self
            .region
            .map_or_else(String::new, |region| format!(" | region {}", region.name()));
        let creation = self
            .creation_frames
            .map_or_else(String::new, |frames| format!(" | creation {frames} frames"));
        growth + &region + &creation
    }

    pub(super) fn print(&self) {
        match self.growth {
            Some(growth) => println!(
                "pool size changes: spread across drains, {}; a generation takes {} frames",
                growth.name(),
                self.creation_frames.unwrap_or(CREATION_FRAMES),
            ),
            None => println!("pool growth: inside one drain, no resize"),
        }
    }
}

pub(crate) fn parse_growth(value: &str) -> Result<WalkGrowth, String> {
    match value.trim() {
        "held" => Ok(WalkGrowth::Held),
        "unheld" => Ok(WalkGrowth::Unheld),
        "refused" => Ok(WalkGrowth::Refused),
        other => Err(format!(
            "{GROWTH_ENV}: {other:?} is none of held, unheld and refused"
        )),
    }
}

pub(crate) fn parse_region(value: &str) -> Result<WalkRegion, String> {
    let refuse = || format!("{REGION_ENV}: {value:?} is neither CELL:METRES nor CELL:METRES:bound");
    let (place, at_bound) = match value.trim().strip_suffix(":bound") {
        Some(place) => (place, true),
        None => (value.trim(), false),
    };
    let (cell, metres) = place.split_once(':').ok_or_else(refuse)?;
    let metres: f32 = metres.trim().parse().map_err(|_| refuse())?;
    if !(metres.is_finite() && metres >= 0.0) {
        return Err(refuse());
    }
    Ok(WalkRegion {
        cell: cell.trim().parse().map_err(|_| refuse())?,
        metres,
        at_bound,
    })
}

/// A positive whole count: a job never lands in the drain that asks for it.
pub(crate) fn parse_creation_frames(value: &str) -> Result<u64, String> {
    match value.trim().parse() {
        Ok(frames) if frames > 0 => Ok(frames),
        _ => Err(format!(
            "{CREATION_FRAMES_ENV}: {value:?} is not a positive whole number"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_lever_parses_and_refuses_by_name() {
        assert_eq!(parse_growth(" unheld "), Ok(WalkGrowth::Unheld));
        assert_eq!(parse_growth("held"), Ok(WalkGrowth::Held));
        assert_eq!(parse_growth("refused"), Ok(WalkGrowth::Refused));
        assert!(parse_growth("spread").unwrap_err().contains(GROWTH_ENV));
        let region = WalkRegion {
            cell: 40,
            metres: 12.5,
            at_bound: false,
        };
        assert_eq!(parse_region("40:12.5"), Ok(region));
        let at_bound = WalkRegion {
            at_bound: true,
            ..region
        };
        assert_eq!(parse_region("40:12.5:bound"), Ok(at_bound));
        for value in ["40", "x:3", "4:-1", "4:nan", ":3", "4:bound", "4:3:margin"] {
            let why = parse_region(value).unwrap_err();
            assert!(why.contains(REGION_ENV), "{why}");
        }
        assert_eq!(parse_creation_frames("6"), Ok(6));
        for value in ["0", "-1", "soon"] {
            let why = parse_creation_frames(value).unwrap_err();
            assert!(why.contains(CREATION_FRAMES_ENV), "{why}");
        }
    }

    // A resize copies beside the drains, and a refused walk measures growth
    // alone.
    #[test]
    fn a_region_needs_a_growth_that_spreads_and_is_permitted() {
        let at = |growth| SizeChangeLevers {
            growth,
            region: Some(WalkRegion {
                cell: 1,
                metres: 8.0,
                at_bound: false,
            }),
            creation_frames: None,
        };
        for growth in [None, Some(WalkGrowth::Refused)] {
            assert!(at(growth).checked().unwrap_err().contains(REGION_ENV));
        }
        for growth in [WalkGrowth::Held, WalkGrowth::Unheld] {
            assert!(at(Some(growth)).checked().is_ok());
        }
        let slow = SizeChangeLevers {
            creation_frames: Some(5),
            ..SizeChangeLevers::UNSET
        };
        assert!(slow.checked().unwrap_err().contains(CREATION_FRAMES_ENV));
    }

    #[test]
    fn the_label_names_what_is_set_and_nothing_else() {
        assert_eq!(SizeChangeLevers::UNSET.label(), "");
        let set = SizeChangeLevers {
            growth: Some(WalkGrowth::Unheld),
            region: Some(WalkRegion {
                cell: 7,
                metres: 24.0,
                at_bound: true,
            }),
            creation_frames: Some(6),
        };
        assert_eq!(
            set.label(),
            " | growth unheld | region 7:24:bound | creation 6 frames"
        );
    }
}
