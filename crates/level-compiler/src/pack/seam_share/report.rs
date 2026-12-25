//! The seam windows as an author reads them, with a warning when this map's
//! share is more than half of what two maps can have between them.
//! See: context/lib/build_pipeline.md §PRL section IDs (SeamWindows, id 63)

use postretro_level_format::level_load_cost::{LevelLoadCost, LoadTerm};
use postretro_level_format::memory_target::SEAM_SIDE_BYTES;

use crate::pack::bound_report::mib;

/// Log target of the exact bytes: `RUST_LOG=info,seam_share=debug`.
const BYTES_LOG_TARGET: &str = "seam_share";

/// One seamless seam's window, at the larger of the sizes its pools take when
/// the map is left and when it is entered.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct PricedSeam {
    pub(super) name: String,
    pub(super) window_bytes: u64,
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
            lines.extend(
                self.warning(seam)
                    .map(|warning| format!("  warning: {warning}")),
            );
        }
        if !self.seams.is_empty() && self.load.is_lower_bound() {
            lines.push(
                "  at least: counts the models this map places and the build can read; scripts may \
                 load more"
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
