//! What made a build re-trace: per stage that re-traces per sample or per
//! ray, the changed lights and source brushes and the work re-traced.
//! See: `context/lib/build_pipeline.md` §Progress reporting, controls, and logging

use serde::Serialize;

use super::SiCount;
use crate::pipeline::StageId;

/// One re-tracing stage's cost this build. A light or brush is named only
/// when it changed and samples re-traced because of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct StageCost {
    /// The stage's Build Summary label.
    pub stage: &'static str,
    /// Lights that re-traced because they changed (moved, added, re-tinted
    /// where the stage stores colour, or flipped embedded), by the label an
    /// author finds the entity under, in light order.
    pub lights: Vec<String>,
    /// Source brushes holding changed geometry that samples re-traced
    /// across, by entity and brush index in the source map, sorted.
    pub brushes: Vec<String>,
    /// Changed faces of the current geometry that name no source brush.
    pub unnamed_faces: usize,
    /// Changed faces whose source brush is unedited since the baseline
    /// build: re-cut because an edit moved a BSP split (a re-partition).
    pub recut_faces: usize,
    /// How many unedited source brushes those faces belong to.
    pub recut_brushes: usize,
    /// Those brushes, by label, sorted; never among [`Self::brushes`].
    pub recut_brush_labels: Vec<String>,
    /// Samples re-traced: lightmap texels, or SH patch sides and the
    /// patches and probes whose recorded rays re-traced.
    pub samples: u64,
    /// Rays re-traced, for a stage that counts them (the SH ray records'
    /// re-trace set); `None` where the stage counts samples alone.
    pub rays: Option<u64>,
}

/// The build's cost causes: one entry per re-tracing stage that re-traced
/// anything, in pipeline order. Empty on a no-op or a build without a cache.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CostCauses {
    pub stages: Vec<StageCost>,
}

impl CostCauses {
    /// Keep `cost` when it re-traced anything.
    pub fn push(&mut self, cost: StageCost) {
        if cost.samples > 0 || cost.rays.is_some_and(|rays| rays > 0) {
            self.stages.push(cost);
        }
    }

    /// [`Self::push`] each cost a stage reported.
    pub fn extend(&mut self, costs: impl IntoIterator<Item = StageCost>) {
        for cost in costs {
            self.push(cost);
        }
    }

    /// The Build Summary's cost lines, one block per stage: what it
    /// re-traced, in SI ([`SiCount`]), then each changed light and source
    /// brush that caused it. The lightmap counts texels, which are not its
    /// progress units (shaft-cull tiles), so its line names them.
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for cost in &self.stages {
            let noun = if cost.stage == StageId::LightmapBake.label() {
                "texels"
            } else {
                "samples"
            };
            let rays = cost
                .rays
                .map_or_else(String::new, |rays| format!(" and {} rays", SiCount(rays)));
            lines.push(format!(
                "  {}: {} {noun}{rays} re-traced",
                cost.stage,
                SiCount(cost.samples)
            ));
            for light in &cost.lights {
                lines.push(format!("    changed light: {light}"));
            }
            for brush in &cost.brushes {
                lines.push(format!("    changed brush: {brush}"));
            }
            if cost.unnamed_faces > 0 {
                lines.push(format!(
                    "    changed faces with no source brush: {}",
                    SiCount::of(cost.unnamed_faces)
                ));
            }
            if cost.recut_faces > 0 {
                lines.push(format!(
                    "    re-partition: {} {} re-cut (in {} unedited {})",
                    SiCount::of(cost.recut_faces),
                    if cost.recut_faces == 1 {
                        "face"
                    } else {
                        "faces"
                    },
                    SiCount::of(cost.recut_brushes),
                    if cost.recut_brushes == 1 {
                        "brush"
                    } else {
                        "brushes"
                    },
                ));
                for brush in cost.recut_brush_labels.iter().take(RECUT_BRUSHES_NAMED) {
                    lines.push(format!("      re-cut brush: {brush}"));
                }
                if cost.recut_brushes > RECUT_BRUSHES_NAMED {
                    lines.push(format!(
                        "      and {} more",
                        SiCount::of(cost.recut_brushes - RECUT_BRUSHES_NAMED)
                    ));
                }
            }
        }
        lines
    }
}

/// Re-cut brushes a stage's re-partition line names before it counts the
/// rest.
const RECUT_BRUSHES_NAMED: usize = 5;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_that_retraced_nothing_is_left_out() {
        let mut causes = CostCauses::default();
        causes.push(StageCost {
            stage: "Lightmap Bake",
            ..StageCost::default()
        });
        causes.push(StageCost {
            stage: "SH Bake",
            rays: Some(0),
            ..StageCost::default()
        });
        assert!(causes.stages.is_empty());
    }

    // S8 and L3: each stage's block counts its re-traced work in SI, the
    // lightmap in texels, and names each changed light and brush under it;
    // faces re-cut in unedited brushes read as a re-partition, naming up to
    // five of those brushes and counting the rest.
    #[test]
    fn the_lines_name_each_cause_under_its_stage() {
        let mut causes = CostCauses::default();
        causes.push(StageCost {
            stage: "Lightmap Bake",
            lights: Vec::new(),
            brushes: vec!["entity 0 'worldspawn' brush 7".to_owned()],
            unnamed_faces: 2,
            recut_faces: 1,
            recut_brushes: 1,
            recut_brush_labels: vec!["entity 0 'worldspawn' brush 2".to_owned()],
            samples: 1_048,
            rays: None,
        });
        causes.push(StageCost {
            stage: "SH Bake",
            lights: vec!["entity 3 'light' at origin \"0 0 0\"".to_owned()],
            brushes: vec!["entity 0 'worldspawn' brush 7".to_owned()],
            unnamed_faces: 0,
            recut_faces: 14,
            recut_brushes: 7,
            recut_brush_labels: (0..7)
                .map(|brush| format!("entity 0 'worldspawn' brush {brush}"))
                .collect(),
            samples: 12,
            rays: Some(41_200),
        });
        assert_eq!(
            causes.lines(),
            [
                "  Lightmap Bake: 1.05k texels re-traced",
                "    changed brush: entity 0 'worldspawn' brush 7",
                "    changed faces with no source brush: 2",
                "    re-partition: 1 face re-cut (in 1 unedited brush)",
                "      re-cut brush: entity 0 'worldspawn' brush 2",
                "  SH Bake: 12 samples and 41.2k rays re-traced",
                "    changed light: entity 3 'light' at origin \"0 0 0\"",
                "    changed brush: entity 0 'worldspawn' brush 7",
                "    re-partition: 14 faces re-cut (in 7 unedited brushes)",
                "      re-cut brush: entity 0 'worldspawn' brush 0",
                "      re-cut brush: entity 0 'worldspawn' brush 1",
                "      re-cut brush: entity 0 'worldspawn' brush 2",
                "      re-cut brush: entity 0 'worldspawn' brush 3",
                "      re-cut brush: entity 0 'worldspawn' brush 4",
                "      and 2 more",
            ]
        );
    }
}
