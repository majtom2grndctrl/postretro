// Reflection-probe reach block of the Build Summary: at `low`, each probe that clipped a primary ray marked approximate with its projected full-reach capture time.
// See: context/lib/build_pipeline.md §Build Cache (Bake fidelity)

use super::{CaptureReach, ClipNote, ProbeReach};
use crate::reflection_probes::capture_exclusion::ProbeExclusion;
use crate::reflection_probes::placement::{PlacedProbe, WORLD_SOURCE_ENTITY};

/// Approximate probes the Build Summary lists by line; the log lists every
/// one.
const LISTED: usize = 16;

/// What each probe's capture clipped, for the Build Summary.
#[derive(Debug, Clone)]
pub(crate) struct ReachReport {
    reach: CaptureReach,
    probes: Vec<ProbeClip>,
}

impl Default for ReachReport {
    fn default() -> Self {
        Self {
            reach: CaptureReach::Full,
            probes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ProbeClip {
    source_entity: u32,
    reach: ProbeReach,
    clip: ClipNote,
}

impl ReachReport {
    /// The report of `probes` captured under `exclusions` (one per probe,
    /// each with its effective reach) at `reach`, each with the clip note
    /// its capture or entry gave. A probe served from a full-reach entry
    /// clipped nothing, so it reads unmarked.
    pub(in crate::reflection_probes) fn new(
        reach: CaptureReach,
        probes: &[PlacedProbe],
        exclusions: &[ProbeExclusion<'_>],
        clips: &[ClipNote],
    ) -> Self {
        Self {
            reach,
            probes: probes
                .iter()
                .zip(exclusions)
                .zip(clips)
                .map(|((probe, exclusion), clip)| ProbeClip {
                    source_entity: probe.source_entity,
                    reach: exclusion.reach(),
                    clip: *clip,
                })
                .collect(),
        }
    }

    /// Per probe in placement order, whether it is marked approximate.
    #[cfg(test)]
    pub(crate) fn approximate(&self) -> Vec<bool> {
        self.probes
            .iter()
            .map(|probe| probe.clip.is_approximate())
            .collect()
    }

    /// Log each approximate probe, every one, at info.
    pub(in crate::reflection_probes) fn log(&self) {
        for (index, probe) in self.probes.iter().enumerate() {
            if probe.clip.is_approximate() {
                log::info!("[ReflectionProbes] {}", probe_line(index, probe));
            }
        }
    }

    /// The block's lines: none at full reach (`high`, `--release`, or reach
    /// 0), else a header with the build's reach and the approximate count,
    /// then the first approximate probes, each with its projected
    /// full-reach capture time, an estimate.
    pub(crate) fn summary_lines(&self) -> Vec<String> {
        if !self.reach.clips() || self.probes.is_empty() {
            return Vec::new();
        }
        let approximate: Vec<(usize, &ProbeClip)> = self
            .probes
            .iter()
            .enumerate()
            .filter(|(_, probe)| probe.clip.is_approximate())
            .collect();
        let reach = match self.reach {
            CaptureReach::Full => unreachable!("full reach writes no block"),
            CaptureReach::TwiceBoxCorner => "twice each box corner".to_owned(),
            CaptureReach::AtLeast(metres) => format!("{metres} m, at least each box corner"),
        };
        let mut lines = vec![format!(
            "Reflection probe reach: low build at {reach}; {} of {} probe(s) approximate",
            approximate.len(),
            self.probes.len(),
        )];
        for (index, probe) in approximate.iter().take(LISTED) {
            lines.push(format!("  {}", probe_line(*index, probe)));
        }
        if approximate.len() > LISTED {
            lines.push(format!(
                "  … and {} more approximate probe(s); the log names each",
                approximate.len() - LISTED
            ));
        }
        lines
    }
}

/// One approximate probe: its reach, the share of its primary rays that
/// clipped, and its projected full-reach capture time.
fn probe_line(index: usize, probe: &ProbeClip) -> String {
    let clip = &probe.clip;
    let projected = match clip.projected_full() {
        Some(time) => format!(
            "est. {:.2} s (capture {:.2} s ÷ (1 − {:.1}%))",
            time.as_secs_f64(),
            clip.time.as_secs_f64(),
            100.0 * clip.share(),
        ),
        None => "est. — (every primary ray clipped)".to_owned(),
    };
    let source = match probe.source_entity {
        WORLD_SOURCE_ENTITY => "worldspawn".to_owned(),
        entity => format!("entity {entity}"),
    };
    format!(
        "probe {index} ({source}): approximate, reach {:.2} m, {} of {} primary ray(s) clipped; \
         full-reach capture {projected}",
        probe.reach.metres(),
        clip.clipped,
        clip.rays,
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn clip(clipped: u64, rays: u64, millis: u64) -> ProbeClip {
        ProbeClip {
            source_entity: 7,
            reach: ProbeReach::Clipped(12.5),
            clip: ClipNote {
                clipped,
                rays,
                time: Duration::from_millis(millis),
            },
        }
    }

    // The projected time is the capture time ÷ (1 − the share clipped): a
    // quarter clipped at 3 s projects 4 s. A probe that clipped nothing is
    // unmarked, and full reach writes no block.
    #[test]
    fn each_clipped_probe_is_marked_with_its_projected_full_reach_time() {
        let report = ReachReport {
            reach: CaptureReach::TwiceBoxCorner,
            probes: vec![
                clip(0, 100, 1_000),
                clip(25, 100, 3_000),
                clip(100, 100, 500),
            ],
        };
        assert_eq!(report.approximate(), [false, true, true]);
        assert_eq!(
            report.summary_lines(),
            [
                "Reflection probe reach: low build at twice each box corner; 2 of 3 probe(s) approximate",
                "  probe 1 (entity 7): approximate, reach 12.50 m, 25 of 100 primary ray(s) clipped; \
                 full-reach capture est. 4.00 s (capture 3.00 s ÷ (1 − 25.0%))",
                "  probe 2 (entity 7): approximate, reach 12.50 m, 100 of 100 primary ray(s) clipped; \
                 full-reach capture est. — (every primary ray clipped)",
            ]
        );
        let full = ReachReport {
            reach: CaptureReach::Full,
            ..report
        };
        assert!(full.summary_lines().is_empty());
    }
}
