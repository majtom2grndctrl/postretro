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
    /// Lights that re-traced because they changed (moved, added, or
    /// re-tinted where the stage stores colour), by the label an author
    /// finds the entity under, in light order.
    pub lights: Vec<String>,
    /// Source brushes holding changed geometry that samples re-traced
    /// across, or a re-framed lightmap chart that re-traced, by entity and
    /// brush index in the source map, sorted.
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
    /// Reaches the stage baked whole, as cold, rather than diff: lights in
    /// the order the stage resolved them, then the SH ray records. A light
    /// baked whole is not a changed light.
    pub baked_whole: Vec<BakedWhole>,
}

/// Why a stage baked a reach whole rather than diff it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BakedWholeReason {
    /// The edit's changed set passed the dense-change threshold: diffing
    /// would cost more than the tracing it saves.
    #[default]
    DenseChange,
    /// The light's embedded-emitter flag flipped since its baseline, which
    /// changes every sample's visibility test. The share fields are zero.
    EmbeddedFlip,
}

/// One reach a stage baked whole rather than diff.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BakedWhole {
    /// The light's label, or `SH ray records` for the build's SH rays.
    pub name: String,
    pub reason: BakedWholeReason,
    /// What the share counts: `lightmap tiles` (a lightmap light's tiles
    /// its changed set reaches), `reach` (an SH layer's reach triangles) or
    /// `map` (the map's triangles, for the ray records).
    pub unit: &'static str,
    /// The changed units, and every unit counted.
    pub changed: u64,
    pub total: u64,
    /// Their share in whole percent, rounded, never 0 for a change.
    pub percent: u64,
}

impl BakedWhole {
    /// Why it baked whole, as the Build Summary reads it.
    fn explain(&self) -> String {
        if self.reason == BakedWholeReason::EmbeddedFlip {
            return "embedded-emitter flag flipped".to_owned();
        }
        let share = match self.unit {
            "lightmap tiles" => format!(
                "changed set reaches {}% of its lightmap tiles",
                self.percent
            ),
            "map" => format!("changed set {}% of the map", self.percent),
            unit => format!("changed set {}% of {unit}", self.percent),
        };
        format!("{share}, past the dense-change threshold")
    }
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
            for whole in &cost.baked_whole {
                lines.push(format!(
                    "    baked whole: {} ({})",
                    whole.name,
                    whole.explain()
                ));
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

    // S8, L3 and L3b: each stage's block counts its re-traced work in SI,
    // the lightmap in texels, and names each changed light and brush under
    // it, and each reach baked whole with its reason (past the dense-change
    // threshold, with its changed share, or a flipped embedded-emitter
    // flag); faces re-cut in unedited brushes read as a
    // re-partition, naming up to five of those brushes and counting the
    // rest.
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
            baked_whole: vec![
                BakedWhole {
                    name: "entity 2 'light' at origin \"0 64 0\"".to_owned(),
                    reason: BakedWholeReason::DenseChange,
                    unit: "lightmap tiles",
                    changed: 96,
                    total: 100,
                    percent: 96,
                },
                BakedWhole {
                    name: "entity 5 'light' at origin \"0 0 64\"".to_owned(),
                    reason: BakedWholeReason::EmbeddedFlip,
                    unit: "lightmap tiles",
                    ..BakedWhole::default()
                },
            ],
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
            baked_whole: vec![
                BakedWhole {
                    name: "entity 4 'light' at origin \"64 0 0\"".to_owned(),
                    reason: BakedWholeReason::DenseChange,
                    unit: "reach",
                    changed: 412,
                    total: 1_030,
                    percent: 40,
                },
                BakedWhole {
                    name: "SH ray records".to_owned(),
                    reason: BakedWholeReason::DenseChange,
                    unit: "map",
                    changed: 436,
                    total: 1_544,
                    percent: 28,
                },
            ],
        });
        assert_eq!(
            causes.lines(),
            [
                "  Lightmap Bake: 1.05k texels re-traced",
                "    baked whole: entity 2 'light' at origin \"0 64 0\" (changed set reaches 96% of its lightmap tiles, past the dense-change threshold)",
                "    baked whole: entity 5 'light' at origin \"0 0 64\" (embedded-emitter flag flipped)",
                "    changed brush: entity 0 'worldspawn' brush 7",
                "    changed faces with no source brush: 2",
                "    re-partition: 1 face re-cut (in 1 unedited brush)",
                "      re-cut brush: entity 0 'worldspawn' brush 2",
                "  SH Bake: 12 samples and 41.2k rays re-traced",
                "    changed light: entity 3 'light' at origin \"0 0 0\"",
                "    baked whole: entity 4 'light' at origin \"64 0 0\" (changed set 40% of reach, past the dense-change threshold)",
                "    baked whole: SH ray records (changed set 28% of the map, past the dense-change threshold)",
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
