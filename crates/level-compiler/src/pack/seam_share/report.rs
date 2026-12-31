//! What each seam costs as an author reads it, with a warning when this map's
//! share is more than half of what two maps can have between them, and for
//! nothing else.
//! See: context/lib/build_pipeline.md §PRL section IDs (SeamWindows, id 63)

use postretro_level_format::level_load_cost::{LevelLoadCost, LoadTerm};
use postretro_level_format::memory_target::SEAM_SIDE_BYTES;
use postretro_level_format::sh_held_compose::HeldComposeWork;

use crate::pack::bound_report::mib;
use crate::seam_windows::{RegionCrossing, SUSTAINED_SPEED_METERS_PER_SECOND};

/// The frame rate a count of frames is read as seconds at.
const FRAMES_PER_SECOND: f64 = 60.0;

/// Log target of the exact bytes: `RUST_LOG=info,seam_share=debug`.
const BYTES_LOG_TARGET: &str = "seam_share";

/// One seamless seam's costs.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PricedSeam {
    pub(super) name: String,
    /// At the larger of the sizes its pools take when the map is left and when
    /// it is entered.
    pub(super) window_bytes: u64,
    /// What the map composes before a player can enter it here.
    pub(super) settle: HeldComposeWork,
    /// What leaving it here gives the next map to load in.
    pub(super) crossing: RegionCrossing,
}

impl PricedSeam {
    /// The time is a floor for composing alone: loading what composes, and the
    /// running level's own work, add to it.
    fn settle_text(&self) -> String {
        let HeldComposeWork {
            rows,
            row_passes,
            frames,
        } = self.settle;
        format!(
            "entering this map here: {rows} rows of probe lighting for the whole seam, \
             {row_passes} row-passes, {frames} frames; composing takes at least {:.1} s at \
             {FRAMES_PER_SECOND} frames a second",
            frames as f64 / FRAMES_PER_SECOND,
        )
    }

    fn crossing_text(&self) -> String {
        let player = format!("a player at {SUSTAINED_SPEED_METERS_PER_SECOND} m/s");
        let seconds = self.crossing.seconds().unwrap_or_default();
        match self.crossing {
            RegionCrossing::WayIn(_) => format!(
                "leaving it here: {player} reaches the seam {seconds:.1} s after entering its \
                 prefetch region"
            ),
            RegionCrossing::FarEnd(_) => format!(
                "leaving it here: the prefetch region takes in every way to the seam; {player} \
                 reaches it in {seconds:.1} s from the far end"
            ),
            RegionCrossing::PastRegion(_) => format!(
                "leaving it here: a way opens straight into the seam, past its prefetch region, \
                 and gives the next map no time to load; {player} reaches the seam in \
                 {seconds:.1} s from the region's far end"
            ),
            RegionCrossing::Apart => {
                "leaving it here: no way leads from the prefetch region to the seam".to_owned()
            }
        }
    }
}

/// What the Build Summary says about seam windows. No seam means no line: a map
/// without a seamless seam has nothing to size.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct SeamShareReport {
    seams: Vec<PricedSeam>,
    /// What the map loads for itself whatever the window.
    load: LevelLoadCost,
}

impl SeamShareReport {
    pub(super) fn new(seams: Vec<PricedSeam>, load: LevelLoadCost) -> Self {
        Self { seams, load }
    }

    /// The Build Summary block.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for seam in &self.seams {
            lines.push(format!(
                "Seam window \"{}\": {} of lighting; this map's share while the seam holds two \
                 maps: {} of {}",
                seam.name,
                mib(seam.window_bytes),
                self.share_text(seam),
                mib(SEAM_SIDE_BYTES),
            ));
            lines.push(format!("  {}", seam.settle_text()));
            lines.push(format!("  {}", seam.crossing_text()));
            lines.extend(
                self.warning(seam)
                    .map(|warning| format!("  warning: {warning}")),
            );
        }
        if !self.seams.is_empty() && self.load.is_lower_bound() {
            lines.push(
                "  share at least: counts the models this map places and the build can read; \
                 scripts may load more"
                    .to_owned(),
            );
        }
        lines
    }

    pub(super) fn log(&self) {
        for seam in &self.seams {
            log::info!(
                "[Compiler] Seam window \"{}\": {} window, {} share",
                seam.name,
                mib(seam.window_bytes),
                self.share_text(seam),
            );
            for text in [seam.settle_text(), seam.crossing_text()] {
                log::info!("[Compiler] Seam window \"{}\", {text}", seam.name);
            }
            log::debug!(
                target: BYTES_LOG_TARGET,
                "Seam window \"{}\": {} bytes",
                seam.name,
                seam.window_bytes
            );
            if let Some(warning) = self.warning(seam) {
                log::warn!("[Compiler] {warning}");
            }
        }
        for (term, bytes) in self.load.terms() {
            log::debug!(target: BYTES_LOG_TARGET, "Level load, {}: {bytes} bytes", term.label());
        }
    }

    fn share(&self, seam: &PricedSeam) -> u64 {
        seam.window_bytes + self.load.total()
    }

    fn share_text(&self, seam: &PricedSeam) -> String {
        let share = mib(self.share(seam));
        if self.load.is_lower_bound() {
            format!("at least {share}")
        } else {
            share
        }
    }

    /// Fires strictly above the threshold. A share that is a lower bound can
    /// only be larger, so it warns just the same.
    fn warning(&self, seam: &PricedSeam) -> Option<String> {
        if self.share(seam) <= SEAM_SIDE_BYTES {
            return None;
        }
        let over = format!(
            "Seam \"{}\": this map's share, {}, is above {}, so two maps this size cannot both \
             stay loaded.",
            seam.name,
            self.share_text(seam),
            mib(SEAM_SIDE_BYTES),
        );
        if seam.window_bytes >= self.load.total() {
            return Some(format!(
                "{over} Most of it is the window: move the seam away from large open areas, put \
                 walls or bends between them, or draw a smaller level_seam_prefetch region."
            ));
        }
        let (largest, bytes) = self
            .load
            .terms()
            .max_by_key(|&(_, bytes)| bytes)
            .unwrap_or((LoadTerm::WorldGeometry, 0));
        Some(format!(
            "{over} Most of it loads whatever the window; the largest part is {}, {}.",
            largest.label(),
            mib(bytes),
        ))
    }
}
