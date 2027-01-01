// Which faces in a seam's cells a light outside it lights: read from the
// lightmap's per-light records and the animated weight maps, and traced only for
// a light whose shadow the engine traces, which no bake records.
// See: context/lib/build_pipeline.md §PRL section IDs (Seam compile checks)

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use postretro_level_format::animated_light_chunks::AnimatedLightChunksSection;
use postretro_level_format::animated_light_weight_maps::AnimatedLightWeightMapsSection;

use super::SeamLights;
use crate::chart_raster::{ChartPlacement, chart_interior_dims, chart_texel_world_position};
use crate::governor::Governor;
use crate::light_namespaces::AnimatedBakedLights;
use crate::lightmap_bake::{
    Chart, contribution_covers_shadowmask, hard_ray_target, light_contribution_and_direction,
};
use crate::lightmap_layer::{LightmapLayer, SharedAtlas, chart_texel_bounds, light_may_reach};
use crate::map_data::{MapLight, ShadowType};
use crate::mover_light_gate::for_each_lit_texel;
use crate::ray_traversal::{AtSky, RAY_EPSILON};
use crate::sh_bake::{RaytracingCtx, segment_clear};

/// The (light, chart) pairs the lightmap walk looks up in the records it bakes
/// or loads. Lights go by their index in the map's light list, charts by face
/// index.
pub(crate) struct SeamFaceWatch {
    /// Per light, each chart in range of it with the chart's bake layer.
    charts: BTreeMap<usize, Vec<(u32, usize)>>,
    lit: Mutex<BTreeSet<(usize, usize)>>,
}

impl SeamFaceWatch {
    /// Whether the walk must read `source`'s records on `layer`.
    pub(crate) fn wants(&self, source: usize, layer: u32) -> bool {
        self.watched(source, layer).next().is_some()
    }

    fn watched(&self, source: usize, layer: u32) -> impl Iterator<Item = usize> {
        self.charts
            .get(&source)
            .into_iter()
            .flatten()
            .filter(move |&&(on, _)| on == layer)
            .map(|&(_, chart)| chart)
    }

    /// Keep each watched chart that `records`, `source`'s on their layer, light.
    pub(crate) fn read(&self, source: usize, records: &LightmapLayer, atlas: &SharedAtlas<'_>) {
        let lit: Vec<(usize, usize)> = self
            .watched(source, records.target_layer)
            .filter(|&chart| {
                let mut lit = false;
                for_each_lit_texel(atlas, records, chart, |_, _| lit = true);
                lit
            })
            .map(|chart| (source, chart))
            .collect();
        self.lit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .extend(lit);
    }
}

/// What a light whose shadow the engine traces is tested against.
pub(crate) struct TracedFaces<'a> {
    pub(crate) ctx: RaytracingCtx<'a>,
    pub(crate) charts: &'a [Chart],
}

impl SeamLights {
    /// What to look up in the lightmap walk for `lights`, with their indices in
    /// the map's light list.
    pub(crate) fn watch_faces(
        &self,
        charts: &[Chart],
        placements: &[ChartPlacement],
        lights: &[(usize, &MapLight)],
    ) -> SeamFaceWatch {
        let pairs = self.pairs_in_range(charts, lights);
        let mut watched: BTreeMap<usize, Vec<(u32, usize)>> = BTreeMap::new();
        for (source, _, chart) in pairs {
            watched
                .entry(source)
                .or_default()
                .push((placements[chart].layer, chart));
        }
        SeamFaceWatch {
            charts: watched,
            lit: Mutex::default(),
        }
    }

    pub(crate) fn add_watched(&mut self, watch: SeamFaceWatch, charts: &[Chart]) {
        let lit = watch
            .lit
            .into_inner()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (source, chart) in lit {
            self.add_face(source, chart, charts[chart].leaf_index);
        }
    }

    /// Add the faces each animated light has a weight on.
    pub(crate) fn add_animated(
        &mut self,
        chunks: &AnimatedLightChunksSection,
        weight_maps: &AnimatedLightWeightMapsSection,
        lights: &AnimatedBakedLights<'_>,
        charts: &[Chart],
    ) {
        for (chunk, rect) in chunks.chunks.iter().zip(&weight_maps.chunk_rects) {
            let face = chunk.face_index as usize;
            let cell = charts[face].leaf_index;
            if !self.seams.iter().any(|seam| seam.holds(cell)) {
                continue;
            }
            let first = rect.texel_offset as usize;
            let texels = &weight_maps.offset_counts[first..][..(rect.width * rect.height) as usize];
            let lit: BTreeSet<u32> = texels
                .iter()
                .flat_map(|texel| {
                    &weight_maps.texel_lights[texel.offset as usize..][..texel.count as usize]
                })
                .filter(|texel| texel.weight > 0.0)
                .map(|texel| texel.light_index)
                .collect();
            for slot in lit {
                self.add_face(lights.entries()[slot as usize].source_index, face, cell);
            }
        }
    }

    /// Add the faces each `sdf`-shadowed light of `lights` reaches. The engine
    /// traces that light's shadow, so no bake holds what it lights: one ray per
    /// texel, from the lightmap's texel centres, until one is clear.
    pub(crate) fn trace_sdf_lights(
        &mut self,
        lights: &[(usize, &MapLight)],
        faces: &TracedFaces<'_>,
        governor: &Governor,
    ) {
        let sdf: Vec<(usize, &MapLight)> = lights
            .iter()
            .filter(|(_, light)| light.shadow_type == ShadowType::Sdf)
            .copied()
            .collect();
        let pairs = self.pairs_in_range(faces.charts, &sdf);
        let lit = governor.ordered_map(0..pairs.len(), 1, |index| {
            let (_, light, chart) = pairs[index];
            some_texel_clear(light, &faces.charts[chart], &faces.ctx)
        });
        for (&(source, _, chart), lit) in pairs.iter().zip(lit) {
            if lit {
                self.add_face(source, chart, faces.charts[chart].leaf_index);
            }
        }
    }

    /// Each light of `lights` with each chart in range of it that lies in a seam
    /// the light stands outside of.
    fn pairs_in_range<'l>(
        &self,
        charts: &[Chart],
        lights: &[(usize, &'l MapLight)],
    ) -> Vec<(usize, &'l MapLight, usize)> {
        let mut pairs = Vec::new();
        for (index, chart) in charts.iter().enumerate() {
            let seams: Vec<_> = self
                .seams
                .iter()
                .filter(|seam| seam.holds(chart.leaf_index))
                .collect();
            if seams.is_empty() {
                continue;
            }
            let bounds = chart_texel_bounds(chart);
            pairs.extend(
                lights
                    .iter()
                    .filter(|(source, light)| {
                        seams.iter().any(|seam| seam.outside.contains_key(source))
                            && light_may_reach(light, bounds)
                    })
                    .map(|&(source, light)| (source, light, index)),
            );
        }
        pairs
    }
}

fn some_texel_clear(light: &MapLight, chart: &Chart, ctx: &RaytracingCtx<'_>) -> bool {
    let (width, height) = chart_interior_dims(chart);
    let lift = chart.normal * RAY_EPSILON;
    let at_sky = AtSky::for_light(light);
    (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| chart_texel_world_position(chart, x, y))
        .any(|centre| {
            let (irradiance, _) = light_contribution_and_direction(light, centre, chart.normal);
            // The floor below which the lightmap records nothing.
            contribution_covers_shadowmask(irradiance.length_squared())
                && segment_clear(ctx, centre + lift, hard_ray_target(centre, light), at_sky)
        })
}
