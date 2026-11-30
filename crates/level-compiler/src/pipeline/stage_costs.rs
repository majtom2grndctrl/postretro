// The Build Summary's cost causes, from the re-tracing stages' locality reports:
// the changed lights and source brushes, and the samples and rays re-traced.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use std::collections::HashMap;

use super::lightmap_stage::LightmapLocality;
use crate::geometry::{GeometryResult, StableFaceId};
use crate::light_namespaces::StaticBakedLights;
use crate::reach_geometry::stable_face_id;
use crate::reporter::StageCost;
use crate::surface_radiance::{
    LayerOutcome, PatchDirectLocality, RayRecordLocality, RecordOutcome, WholeReason,
};

use super::StageId;

/// How an author finds a light or a brush: the source map's labels, and the
/// geometry a stage traced with its faces' source brushes.
pub(super) struct CostNames<'a> {
    pub(super) geometry: &'a GeometryResult,
    /// Per face of `geometry`, its source brush index, when it has one.
    pub(super) face_brushes: &'a [Option<u32>],
    pub(super) brush_labels: &'a [String],
    pub(super) light_labels: &'a [String],
}

impl CostNames<'_> {
    fn light(&self, source_index: usize) -> String {
        self.light_labels
            .get(source_index)
            .cloned()
            .unwrap_or_else(|| format!("light {source_index}"))
    }

    /// The source brushes holding `faces`, sorted, once each, and how many
    /// of `faces` name none.
    fn brushes(&self, faces: &[StableFaceId]) -> (Vec<String>, usize) {
        if faces.is_empty() {
            return (Vec::new(), 0);
        }
        let by_id: HashMap<StableFaceId, usize> = (0..self.geometry.face_index_ranges.len())
            .map(|face| (stable_face_id(self.geometry, face), face))
            .collect();
        let mut brushes: Vec<u32> = Vec::new();
        let mut unnamed = 0;
        for id in faces {
            match by_id
                .get(id)
                .and_then(|&face| self.face_brushes.get(face).copied().flatten())
            {
                Some(brush) => brushes.push(brush),
                None => unnamed += 1,
            }
        }
        brushes.sort_unstable();
        brushes.dedup();
        let labels = brushes
            .into_iter()
            .map(|brush| {
                self.brush_labels
                    .get(brush as usize)
                    .cloned()
                    .unwrap_or_else(|| format!("brush {brush}"))
            })
            .collect();
        (labels, unnamed)
    }
}

fn sorted_union(
    sets: impl IntoIterator<Item = impl IntoIterator<Item = StableFaceId>>,
) -> Vec<StableFaceId> {
    let mut faces: Vec<StableFaceId> = sets.into_iter().flatten().collect();
    faces.sort_unstable();
    faces.dedup();
    faces
}

/// The lightmap's cost: texels re-traced; each light that re-traced with no
/// baseline of its own (moved, added, or flipped embedded), and each source
/// brush whose changed geometry a diffed light re-traced across. `None` when
/// no light found anything of an earlier build: a cold cache explains the
/// whole bake, so nothing is named.
pub(super) fn lightmap_cost(
    locality: &LightmapLocality,
    names: &CostNames<'_>,
) -> Option<StageCost> {
    let knew_map = locality
        .lights
        .iter()
        .any(|light| light.diffed || light.hits > 0 || light.copied > 0);
    if !knew_map {
        return None;
    }
    let lights = locality
        .lights
        .iter()
        .filter(|light| light.retraced > 0 && !light.diffed)
        .map(|light| names.light(light.source_index))
        .collect();
    let (brushes, unnamed_faces) = names.brushes(&locality.changed_faces);
    Some(StageCost {
        stage: StageId::LightmapBake.label(),
        lights,
        brushes,
        unnamed_faces,
        samples: locality.retraced(),
        rays: None,
    })
}

/// The SH base's cost: patch-direct samples, and the patches and probes
/// whose recorded rays re-traced, with the re-trace set's rays. A light is
/// named when its layer shaded whole for want of a baseline (its content
/// changed: moved, added, re-tinted or dimmed) or for an embedded flip; a
/// brush when a diffed layer or the ray records re-traced across it. `None`
/// when nothing of an earlier build served.
pub(super) fn sh_cost(
    patch_direct: &PatchDirectLocality,
    ray_records: &RayRecordLocality,
    static_lights: &StaticBakedLights<'_>,
    names: &CostNames<'_>,
) -> Option<StageCost> {
    let recorded_baseline = matches!(
        ray_records.outcome,
        RecordOutcome::Recorded { baseline: true, .. }
    );
    let knew_map = recorded_baseline
        || patch_direct
            .layers
            .iter()
            .any(|layer| matches!(layer.outcome, LayerOutcome::Hit | LayerOutcome::Diffed));
    if !knew_map {
        return None;
    }
    let entries = static_lights.entries();
    let lights = patch_direct
        .layers
        .iter()
        .filter(|layer| {
            layer.retraced_samples > 0
                && matches!(
                    layer.outcome,
                    LayerOutcome::Whole(WholeReason::NoBaseline | WholeReason::EmbeddedFlip)
                )
        })
        .filter_map(|layer| entries.get(layer.static_light))
        .map(|entry| names.light(entry.source_index))
        .collect();
    let faces = sorted_union(
        patch_direct
            .layers
            .iter()
            .map(|layer| layer.changed_faces.iter().copied())
            .chain(std::iter::once(ray_records.changed_faces.iter().copied())),
    );
    let (brushes, unnamed_faces) = names.brushes(&faces);
    Some(StageCost {
        stage: StageId::ShBake.label(),
        lights,
        brushes,
        unnamed_faces,
        samples: patch_direct.retraced_samples()
            + ray_records.patch.retraced_samples
            + ray_records.probe.retraced_samples,
        rays: Some(ray_records.retrace_set()),
    })
}
