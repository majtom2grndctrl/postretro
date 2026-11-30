//! The Build Summary a successful build prints.
//! See: `context/lib/build_pipeline.md`.

use std::time::Duration;

/// A successful build's closing summary: stage timings, then detail blocks.
#[derive(Debug)]
pub struct BuildSummary {
    pub timings: Vec<(&'static str, Duration)>,
    pub total: Duration,
    /// Lines printed after the timings and a blank line, each carrying its
    /// own indent: e.g. the mover-lighting block.
    pub details: Vec<String>,
}

impl BuildSummary {
    /// Print to stdout; every frontend prints the same text.
    pub fn print(&self) {
        println!("\nBuild Summary:");
        for (name, duration) in &self.timings {
            println!("  {: <15} {:>6.2}s", name, duration.as_secs_f32());
        }
        println!("  {: <15} {:>6.2}s", "Total", self.total.as_secs_f32());
        if !self.details.is_empty() {
            println!();
            for line in &self.details {
                println!("{line}");
            }
        }
    }
}
