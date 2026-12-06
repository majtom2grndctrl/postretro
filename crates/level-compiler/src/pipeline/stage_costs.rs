// The Build Summary's cost causes, from the re-tracing stages' locality reports:
// the changed lights and source brushes, and the samples and rays re-traced.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use std::collections::HashMap;
use std::time::Instant;

use super::lightmap_stage::LightmapLocality;
use crate::cache::StageCache;
use crate::geometry::{GeometryResult, StableFaceId};
use crate::light_namespaces::StaticBakedLights;
use crate::map_data::MapData;
use crate::reach_geometry::ChangedShare;
use crate::reporter::{BakedWhole, BakedWholeReason, CostCauses, StageCost, Timings, WallSpan};
use crate::surface_radiance::{
    LayerOutcome, PatchDirectLocality, RayRecordLocality, RecordOutcome, WholeReason,
};

use super::StageId;

pub(super) mod recut;

use recut::BrushEdits;

/// How an author finds a light or a brush: the source map's labels, and the
/// geometry a stage traced with its faces' source brushes.
pub(super) struct CostNames<'a> {
    pub(super) geometry: &'a GeometryResult,
    /// Per face of `geometry`, its source brush index, when it has one.
    pub(super) face_brushes: &'a [Option<u32>],
    pub(super) brush_labels: &'a [String],
    pub(super) light_labels: &'a [String],
    /// Which source brushes changed since the baseline build; `None` names
    /// every changed face's brush as edited.
    pub(super) edits: Option<&'a BrushEdits>,
}

/// The source brushes behind a stage's changed faces.
#[derive(Default)]
struct BrushCauses {
    /// Edited or new brushes, by label, sorted, once each.
    edited: Vec<String>,
    /// Changed faces that name no source brush.
    unnamed_faces: usize,
    /// Changed faces of unedited brushes: re-cut by a moved BSP split.
    recut_faces: usize,
    /// Those faces' brushes, by label, sorted, once each.
    recut_brushes: Vec<String>,
}

impl CostNames<'_> {
    fn light(&self, source_index: usize) -> String {
        self.light_labels
            .get(source_index)
            .cloned()
            .unwrap_or_else(|| format!("light {source_index}"))
    }

    /// The source brushes holding `faces`: edited ones apart from those
    /// whose faces were only re-cut, and the faces that name none. The
    /// brushes of `reframed` faces read as edited whatever their record
    /// says: a re-framed chart kept its stable id, so no BSP split re-cut it.
    fn brushes(&self, faces: &[StableFaceId], reframed: &[StableFaceId]) -> BrushCauses {
        if faces.is_empty() && reframed.is_empty() {
            return BrushCauses::default();
        }
        let by_id: HashMap<StableFaceId, usize> = (0..self.geometry.face_index_ranges.len())
            .map(|face| (self.geometry.face_id(face), face))
            .collect();
        let brush_of = |id: &StableFaceId| {
            by_id
                .get(id)
                .and_then(|&face| self.face_brushes.get(face).copied().flatten())
        };
        let mut causes = BrushCauses::default();
        let (mut edited, mut recut): (Vec<u32>, Vec<u32>) = (Vec::new(), Vec::new());
        for id in faces {
            match brush_of(id) {
                Some(brush) if self.edits.is_some_and(|edits| !edits.edited(brush)) => {
                    causes.recut_faces += 1;
                    recut.push(brush);
                }
                Some(brush) => edited.push(brush),
                None => causes.unnamed_faces += 1,
            }
        }
        for id in reframed
            .iter()
            .filter(|&id| faces.binary_search(id).is_err())
        {
            match brush_of(id) {
                Some(brush) => edited.push(brush),
                None => causes.unnamed_faces += 1,
            }
        }
        causes.edited = self.labels(edited);
        causes.recut_brushes = self.labels(recut);
        causes
    }

    fn labels(&self, mut brushes: Vec<u32>) -> Vec<String> {
        brushes.sort_unstable();
        brushes.dedup();
        brushes
            .into_iter()
            .map(|brush| {
                self.brush_labels
                    .get(brush as usize)
                    .cloned()
                    .unwrap_or_else(|| format!("brush {brush}"))
            })
            .collect()
    }
}

/// A reach baked whole past the dense-change threshold, as the Build
/// Summary names it.
fn baked_whole(name: String, unit: &'static str, share: ChangedShare) -> BakedWhole {
    BakedWhole {
        name,
        reason: BakedWholeReason::DenseChange,
        unit,
        changed: share.changed,
        total: share.reach,
        percent: share.percent(),
    }
}

/// A light baked whole because its embedded-emitter flag flipped: no share
/// explains it.
fn flipped_whole(name: String, unit: &'static str) -> BakedWhole {
    BakedWhole {
        name,
        reason: BakedWholeReason::EmbeddedFlip,
        unit,
        ..BakedWhole::default()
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
/// baseline of its own (moved or added), each light baked whole past the
/// dense-change threshold or for a flipped embedded-emitter flag, each
/// source brush whose changed geometry a light that found its baseline
/// re-traced across, and each brush whose re-framed charts re-traced.
/// `None` when no light found anything of an earlier build: a cold cache
/// explains the whole bake, so nothing is named.
pub(super) fn lightmap_cost(
    locality: &LightmapLocality,
    names: &CostNames<'_>,
) -> Option<StageCost> {
    let knew_map = locality.lights.iter().any(|light| {
        light.diffed
            || light.dense.is_some()
            || light.embedded_flip
            || light.hits > 0
            || light.copied > 0
    });
    if !knew_map {
        return None;
    }
    let lights = locality
        .lights
        .iter()
        .filter(|light| {
            light.retraced > 0 && !light.diffed && light.dense.is_none() && !light.embedded_flip
        })
        .map(|light| names.light(light.source_index))
        .collect();
    let whole = locality
        .lights
        .iter()
        .filter_map(|light| {
            let name = || names.light(light.source_index);
            match light.dense {
                Some(share) => Some(baked_whole(name(), "lightmap tiles", share)),
                None if light.embedded_flip && light.retraced > 0 => {
                    Some(flipped_whole(name(), "lightmap tiles"))
                }
                None => None,
            }
        })
        .collect();
    let causes = names.brushes(&locality.changed_faces, &locality.reframed_faces);
    Some(StageCost {
        stage: StageId::LightmapBake.label(),
        lights,
        brushes: causes.edited,
        unnamed_faces: causes.unnamed_faces,
        recut_faces: causes.recut_faces,
        recut_brushes: causes.recut_brushes.len(),
        recut_brush_labels: causes.recut_brushes,
        samples: locality.retraced(),
        rays: None,
        baked_whole: whole,
    })
}

/// The SH cost accounting's Build Summary row: reading the brush sources
/// and naming the SH base's cost causes.
pub(super) const SH_COST_ROW: &str = "SH Cost Accounting";

/// The SH base's cost causes, named against the pre-cut world it traced,
/// and the brush sources the lightmap's cost reads too. Both cost stages
/// tell edited brushes from re-cut ones by the nearest earlier build's
/// brush record; this build files its own at success.
#[allow(clippy::too_many_arguments)]
pub(super) fn sh_base_causes(
    stage_cache: &Option<StageCache>,
    map_data: &MapData,
    sh_patch_direct: PatchDirectLocality,
    sh_ray_records: RayRecordLocality,
    static_baked_lights: &StaticBakedLights<'_>,
    geo_result: &GeometryResult,
    face_brushes: &[Option<u32>],
    timings: &mut Timings,
) -> (recut::BrushSources, CostCauses) {
    let started = Instant::now();
    let brush_sources = recut::brush_sources(stage_cache.as_ref(), map_data);
    let mut cost_causes = CostCauses::default();
    cost_causes.extend(sh_cost(
        &sh_patch_direct,
        &sh_ray_records,
        static_baked_lights,
        &CostNames {
            geometry: geo_result,
            face_brushes,
            brush_labels: &map_data.brush_source_labels,
            light_labels: &map_data.light_source_labels,
            edits: brush_sources.edits(),
        },
    ));
    drop((sh_patch_direct, sh_ray_records));
    timings.row(SH_COST_ROW, WallSpan::since(started));
    (brush_sources, cost_causes)
}

/// The SH base's cost: patch-direct samples, and the patches and probes
/// whose recorded rays re-traced, with the re-trace set's rays. A light is
/// named changed when its layer shaded whole for want of a baseline (its
/// content changed: moved, added, re-tinted or dimmed), and baked whole when
/// its layer passed the dense-change threshold or its embedded-emitter flag
/// flipped; a brush when a diffed layer or the ray records re-traced across
/// it. `None` when nothing of an earlier build served.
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
        || patch_direct.layers.iter().any(|layer| {
            matches!(
                layer.outcome,
                LayerOutcome::Hit
                    | LayerOutcome::Diffed
                    | LayerOutcome::Whole(WholeReason::Dense(_) | WholeReason::EmbeddedFlip)
            )
        });
    if !knew_map {
        return None;
    }
    let entries = static_lights.entries();
    let lights = patch_direct
        .layers
        .iter()
        .filter(|layer| {
            layer.retraced_samples > 0
                && matches!(layer.outcome, LayerOutcome::Whole(WholeReason::NoBaseline))
        })
        .filter_map(|layer| entries.get(layer.static_light))
        .map(|entry| names.light(entry.source_index))
        .collect();
    let mut whole: Vec<BakedWhole> = patch_direct
        .layers
        .iter()
        .filter_map(|layer| match layer.outcome {
            LayerOutcome::Whole(WholeReason::Dense(share)) => entries
                .get(layer.static_light)
                .map(|entry| baked_whole(names.light(entry.source_index), "reach", share)),
            LayerOutcome::Whole(WholeReason::EmbeddedFlip) if layer.retraced_samples > 0 => entries
                .get(layer.static_light)
                .map(|entry| flipped_whole(names.light(entry.source_index), "reach")),
            _ => None,
        })
        .collect();
    if let Some(share) = ray_records.dense {
        whole.push(baked_whole("SH ray records".to_owned(), "map", share));
    }
    let faces = sorted_union(
        patch_direct
            .layers
            .iter()
            .map(|layer| layer.changed_faces.iter().copied())
            .chain(std::iter::once(ray_records.changed_faces.iter().copied())),
    );
    let causes = names.brushes(&faces, &[]);
    Some(StageCost {
        stage: StageId::ShBake.label(),
        lights,
        brushes: causes.edited,
        unnamed_faces: causes.unnamed_faces,
        recut_faces: causes.recut_faces,
        recut_brushes: causes.recut_brushes.len(),
        recut_brush_labels: causes.recut_brushes,
        samples: patch_direct.retraced_samples()
            + ray_records.patch.retraced_samples
            + ray_records.probe.retraced_samples,
        rays: Some(ray_records.retrace_set()),
        baked_whole: whole,
    })
}
