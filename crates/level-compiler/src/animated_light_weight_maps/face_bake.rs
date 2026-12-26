// One animated face's light-independent setup, and one light's weight-map texels and texel-step scan on it.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use glam::Vec3;

use postretro_level_format::animated_light_chunks::AnimatedLightChunk;
use postretro_level_format::animated_light_weight_maps::{
    ChunkAtlasRect, TexelLight, TexelLightEntry,
};

use super::static_atlas_frame::chunk_atlas_rect;
use super::{ChunkBakeResult, WEIGHT_EPSILON, WeightMapInputs, contribution_to_weight};
use crate::chart_raster::{
    CHART_PADDING_TEXELS, chart_interior_dims, chart_texel_seed, chart_texel_world_position,
};
use crate::lightmap_bake::{Chart, light_contribution_and_direction};
use crate::map_data::ShadowType;
use crate::ray_traversal::{AtSky, segment_clear};
use crate::texel_footprint::{
    ClipBand, ClipReach, ProbeEarlyOut, TexelFrame, TexelSampler, TexelSite, lead_in_clear,
};
use crate::texel_step_detector::{ChartSteps, CutSites, TexelRect, scan_chart};

/// One light slot's `(rect texel, entry)` pairs, in rect order.
type SlotEntries = Vec<(u32, TexelLight)>;

/// One chunk of a face, as every light's bake on it reads it.
struct ChunkLayout<'a> {
    /// In bake-layer texels: turned when the chart is stored transposed.
    rect: ChunkAtlasRect,
    layer: u32,
    /// The chart is stored transposed, so the rect's rows are its columns.
    transposed: bool,
    lights: &'a [u32],
    /// The rect's first texel in chart interior coordinates.
    interior_origin: [i32; 2],
    /// The rect's texels inside the chart interior, in interior coordinates:
    /// `[x0, x1, y0, y1]`, ends exclusive. Empty for a degenerate chart.
    span: [i32; 4],
}

impl ChunkLayout<'_> {
    fn is_empty(&self) -> bool {
        self.span[0] >= self.span[1] || self.span[2] >= self.span[3]
    }

    fn holds(&self, light: u32) -> bool {
        self.lights.contains(&light)
    }

    /// Per-texel offset/count entries and the light pool from `entries`, one
    /// list per light slot: texels in row-major rect order, each texel's
    /// lights in the chunk's list order.
    fn into_result(self, entries: Vec<SlotEntries>) -> ChunkBakeResult {
        let texel_count = (self.rect.width * self.rect.height) as usize;
        let mut offset_counts = Vec::with_capacity(texel_count);
        let mut texel_lights = Vec::new();
        let mut cursors = vec![0usize; entries.len()];
        for texel in 0..texel_count as u32 {
            let offset = texel_lights.len() as u32;
            for (slot, entries) in entries.iter().enumerate() {
                if let Some(&(at, entry)) = entries.get(cursors[slot])
                    && at == texel
                {
                    texel_lights.push(entry);
                    cursors[slot] += 1;
                }
            }
            offset_counts.push(TexelLightEntry {
                offset,
                count: texel_lights.len() as u32 - offset,
            });
        }
        ChunkBakeResult {
            rect: self.rect,
            layer: self.layer,
            offset_counts,
            texel_lights,
        }
    }
}

/// What every light's bake on one face shares: the face's chart, its chunks
/// in the order it was given them, the lights they list that bake here, and
/// the light-independent clip pre-pass.
pub(super) struct FaceSetup<'a> {
    pub(super) face: usize,
    pub(super) chart: &'a Chart,
    chunks: Vec<ChunkLayout<'a>>,
    /// Distinct non-`sdf` lights the face's chunks list, ascending.
    pub(super) lights: Vec<u32>,
    frame: TexelFrame,
    band: ClipBand,
    /// Whether the clip pre-pass runs: the floor is on, the chart is usable
    /// and some light bakes here.
    wants_clip_reach: bool,
    /// The pre-pass, run by the first light that traces on the face, so a
    /// face every light's entry serves never runs it.
    clip_reach: OnceLock<Option<ClipReach>>,
}

/// One light's weights on one face before placement: every texel it
/// weights, in chart-interior coordinates, and its texel-step scan. Chart
/// texels and the scan never read where the chart is placed, so a weight-map
/// entry stores this and a placement shift elsewhere costs no re-trace.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LightTexels {
    /// Ascending by `(y, x)`, each texel once.
    pub(super) texels: Vec<TexelWeight>,
    pub(super) steps: Option<StepScan>,
}

/// One weighted texel in chart-interior coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TexelWeight {
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) weight: f32,
    pub(super) direction_oct: [u16; 2],
}

/// [`ChartSteps`] without its face index, which placement supplies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct StepScan {
    pub(super) pairs: u64,
    pub(super) worst_difference: f32,
    pub(super) first: [u32; 2],
    pub(super) position: Vec3,
}

/// One light's bake on one face.
pub(super) struct LightBake {
    /// Per chunk that lists the light: its position among the face's chunks,
    /// the light's slot in its list, and its `(rect texel, entry)` pairs in
    /// rect order.
    entries: Vec<(usize, usize, SlotEntries)>,
    pub(super) steps: Option<ChartSteps>,
    /// Time spent laying out and scanning the visibility grid.
    pub(super) detector: Duration,
}

impl<'a> FaceSetup<'a> {
    /// Lay out the chunks `chunk_indices` (into the chunk section, all on one
    /// face) and run the face's clip pre-pass.
    pub(super) fn new(inputs: &WeightMapInputs<'a>, chunk_indices: &[usize]) -> Self {
        let chunks = &inputs.chunk_section.chunks;
        let face = chunks[chunk_indices[0]].face_index as usize;
        let chart = &inputs.face_charts[face];
        let placement = inputs.face_placements[face];
        let (interior_w, interior_h) = chart_interior_dims(chart);
        let chart_usable = chart.uv_extent[0] > 0.0 && chart.uv_extent[1] > 0.0;
        let padding = CHART_PADDING_TEXELS as i32;

        let layouts: Vec<ChunkLayout<'a>> = chunk_indices
            .iter()
            .map(|&index| {
                let chunk: &AnimatedLightChunk = &chunks[index];
                debug_assert_eq!(chunk.face_index as usize, face);
                let (x, y, width, height) = chunk_atlas_rect(
                    chart,
                    placement,
                    chunk.uv_min,
                    chunk.uv_max,
                    inputs.atlas_width,
                    inputs.atlas_height,
                );
                let start = chunk.index_offset as usize;
                let lights =
                    &inputs.chunk_section.light_indices[start..start + chunk.index_count as usize];
                // The chunk builder lists each candidate light once, so a
                // light owns one slot and one task's entries fill it.
                debug_assert!(
                    lights
                        .iter()
                        .enumerate()
                        .all(|(i, light)| !lights[..i].contains(light)),
                    "chunk {index} lists a light twice: {lights:?}"
                );
                // Texels past the chart's interior (outward rounding) stay
                // empty. Origin and span are chart-local, turned back from a
                // transposed chart's placed rect.
                let (local_x, local_y) =
                    placement.orient(x as i32 - placement.x as i32, y as i32 - placement.y as i32);
                let (local_width, local_height) = placement.orient(width as i32, height as i32);
                let interior_origin = [local_x - padding, local_y - padding];
                let span = if chart_usable {
                    [
                        interior_origin[0].max(0),
                        (interior_origin[0] + local_width).min(interior_w),
                        interior_origin[1].max(0),
                        (interior_origin[1] + local_height).min(interior_h),
                    ]
                } else {
                    [0; 4]
                };
                ChunkLayout {
                    rect: ChunkAtlasRect {
                        compact_x: x,
                        compact_y: y,
                        width,
                        height,
                        texel_offset: 0, // filled by the caller
                        block: 0,        // filled by the caller
                    },
                    layer: placement.layer,
                    transposed: placement.transposed,
                    lights,
                    interior_origin,
                    span,
                }
            })
            .collect();

        // Disjoint-direct exclusion at the direct weight-map consumer: `sdf`
        // lights resolve their direct term at runtime, so they contribute no
        // baked `lm_anim` weight. They stay in `inputs.lights`, so indices
        // align with the chunk section and the delta-SH bake.
        let mut lights: Vec<u32> = layouts
            .iter()
            .flat_map(|chunk| chunk.lights.iter().copied())
            .filter(|&light| inputs.lights[light as usize].shadow_type != ShadowType::Sdf)
            .collect();
        lights.sort_unstable();
        lights.dedup();

        Self {
            face,
            chart,
            chunks: layouts,
            wants_clip_reach: inputs.penumbra_floor && chart_usable && !lights.is_empty(),
            lights,
            frame: TexelFrame::for_chart(chart),
            band: ClipBand::for_chart(chart),
            clip_reach: OnceLock::new(),
        }
    }

    /// The face's clip pre-pass, light-independent, so one serves every
    /// light that traces here. Another light's task on this face waits for
    /// the first; the pre-pass runs no parallel work, so it never waits on
    /// a worker that is waiting on it.
    fn clip_reach(&self, inputs: &WeightMapInputs<'_>) -> Option<&ClipReach> {
        self.clip_reach
            .get_or_init(|| {
                self.wants_clip_reach.then(|| {
                    ClipReach::rasterized(
                        self.chart,
                        inputs.bvh,
                        inputs.primitives,
                        inputs.geometry,
                    )
                })
            })
            .as_ref()
    }

    /// The chart-interior spans `[x0, x1, y0, y1]` (ends exclusive) of the
    /// non-empty chunks that list `light_index`, in chunk order: the texels
    /// the light's bake here covers.
    pub(super) fn light_spans(&self, light_index: u32) -> impl Iterator<Item = [i32; 4]> + '_ {
        self.chunks
            .iter()
            .filter(move |chunk| chunk.holds(light_index) && !chunk.is_empty())
            .map(|chunk| chunk.span)
    }

    /// Bake `light_index` over every chunk of the face that lists it, then
    /// scan its visibility for texel steps, and place the result in the
    /// chunks' rects. `early_out` is the light's footprint early-out, from
    /// its embedded-emitter flag in production.
    pub(super) fn bake_light(
        &self,
        inputs: &WeightMapInputs<'_>,
        sites: &CutSites<'_>,
        light_index: u32,
        early_out: ProbeEarlyOut,
    ) -> LightBake {
        let (texels, detector) = self.trace_light(inputs, sites, light_index, early_out);
        let mut bake = self.place_light(light_index, &texels);
        bake.detector = detector;
        bake
    }

    /// The texels `light_index` weights over every chunk of the face that
    /// lists it, and its texel-step scan, with the detector's time.
    ///
    /// The grid holds the light's raw visibility before weighting over the
    /// texels those chunks cover, absent where it contributes no weight. The
    /// weight stores visibility times the weight and drops texels below the
    /// weight epsilon, so no such grid survives the bake; this task's is the
    /// only one it holds, dropped on return. A texel two chunks share is
    /// traced once: its value reads the texel alone.
    pub(super) fn trace_light(
        &self,
        inputs: &WeightMapInputs<'_>,
        sites: &CutSites<'_>,
        light_index: u32,
        early_out: ProbeEarlyOut,
    ) -> (LightTexels, Duration) {
        let chart = self.chart;
        let light = &inputs.lights[light_index as usize];
        let mut detector = Duration::ZERO;
        // The grid spans the texels of the chunks that list this light.
        let Some(region) = self
            .light_spans(light_index)
            .reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].max(b[1]),
                    a[2].min(b[2]),
                    a[3].max(b[3]),
                ]
            })
            .map(|[x0, x1, y0, y1]| TexelRect {
                x: x0 as u32,
                y: y0 as u32,
                width: (x1 - x0) as u32,
                height: (y1 - y0) as u32,
            })
        else {
            // Every chunk listing the light is empty; its slots stay empty.
            let texels = LightTexels {
                texels: Vec::new(),
                steps: None,
            };
            return (texels, detector);
        };
        let clear = |from, to, at_sky| {
            segment_clear(
                inputs.bvh,
                inputs.primitives,
                inputs.geometry,
                from,
                to,
                at_sky,
            )
        };
        let at_sky = AtSky::for_light(light);
        let light_clear = |from, to| clear(from, to, at_sky);
        let wall_clear = |from, to| clear(from, to, AtSky::Blocked);
        let lead_in = |from, to| {
            lead_in_clear(
                inputs.bvh,
                inputs.primitives,
                inputs.geometry,
                &self.band,
                from,
                to,
            )
        };
        let clip_reach = self.clip_reach(inputs);

        let started = Instant::now();
        let mut grid = vec![f32::NAN; (region.width * region.height) as usize];
        detector += started.elapsed();
        let mut visited = vec![false; grid.len()];

        let sampler = TexelSampler::with_early_out(
            light,
            inputs.area_sample_count,
            inputs.penumbra_floor,
            early_out,
        );
        let mut texels = Vec::new();
        for [x0, x1, y0, y1] in self.light_spans(light_index) {
            for ty in y0..y1 {
                for tx in x0..x1 {
                    let cell =
                        ((ty as u32 - region.y) * region.width + (tx as u32 - region.x)) as usize;
                    if std::mem::replace(&mut visited[cell], true) {
                        continue;
                    }
                    let world_p = chart_texel_world_position(chart, tx, ty);
                    let (contribution, dir) =
                        light_contribution_and_direction(light, world_p, chart.normal);
                    let weight = contribution_to_weight(contribution, light.color, light.intensity);
                    if weight <= WEIGHT_EPSILON {
                        continue;
                    }
                    // The static bake's seed and footprint for this chart
                    // texel, so the animated weights and the static
                    // lightmap draw the same samples there. N·L, falloff and
                    // weight stay at the centre; visibility is filtered over
                    // the footprint unless the floor is off.
                    let site = TexelSite {
                        world_p,
                        normal: chart.normal,
                        seed: chart_texel_seed(chart, tx, ty),
                        frame: self.frame,
                        may_clip: clip_reach.is_none_or(|reach| reach.may_clip(tx, ty)),
                    };
                    let visibility =
                        sampler.visibility(light, &site, light_clear, wall_clear, lead_in);
                    grid[cell] = visibility;
                    // The visibility fraction scales the weight, so a
                    // penumbra texel carries a fraction and the shadow's
                    // shape holds as the light's intensity animates; a fully
                    // occluded texel emits no entry.
                    if visibility <= 0.0 {
                        continue;
                    }
                    // The compose pass weights the incoming direction by the
                    // light's per-frame radiance to fuse a runtime
                    // dominant-direction atlas. `weight > EPSILON` already
                    // gated out the degenerate zero-distance case.
                    texels.push(TexelWeight {
                        x: tx as u32,
                        y: ty as u32,
                        weight: weight * visibility,
                        direction_oct: postretro_level_format::octahedral::encode(
                            dir.x, dir.y, dir.z,
                        ),
                    });
                }
            }
        }
        texels.sort_unstable_by_key(|texel| (texel.y, texel.x));

        let started = Instant::now();
        let steps = scan_chart(
            chart,
            self.face,
            sites,
            region,
            |y, row| {
                let start = (y * region.width) as usize;
                for (texel, &visibility) in row
                    .iter_mut()
                    .zip(&grid[start..start + region.width as usize])
                {
                    *texel = (!visibility.is_nan()).then_some(visibility);
                }
            },
            wall_clear,
            inputs.step_threshold,
        )
        .map(|steps| StepScan {
            pairs: steps.pairs as u64,
            worst_difference: steps.worst_difference,
            first: steps.first,
            position: steps.position,
        });
        detector += started.elapsed();
        (LightTexels { texels, steps }, detector)
    }

    /// `texels`, `light_index`'s weights on this face, placed into the
    /// rect of every chunk that lists the light, in each rect's row-major
    /// order, with the scan named by this face.
    pub(super) fn place_light(&self, light_index: u32, texels: &LightTexels) -> LightBake {
        let mut entries = Vec::new();
        for (position, chunk) in self.chunks.iter().enumerate() {
            let Some(slot) = chunk.lights.iter().position(|&l| l == light_index) else {
                continue;
            };
            let mut chunk_entries = Vec::new();
            let [x0, x1, y0, y1] = chunk.span;
            for ty in y0..y1 {
                // This row's weighted texels, ascending by x.
                let row_start = texels
                    .texels
                    .partition_point(|t| (t.y, t.x) < (ty as u32, x0 as u32));
                for texel in texels.texels[row_start..]
                    .iter()
                    .take_while(|t| t.y == ty as u32 && t.x < x1 as u32)
                {
                    let entry = TexelLight {
                        light_index,
                        weight: texel.weight,
                        direction_oct: texel.direction_oct,
                    };
                    // The texel's slot in the placed rect, row-major there.
                    let local = (
                        texel.x as i32 - chunk.interior_origin[0],
                        ty - chunk.interior_origin[1],
                    );
                    let (rect_x, rect_y) = if chunk.transposed {
                        (local.1, local.0)
                    } else {
                        local
                    };
                    let at = rect_y as u32 * chunk.rect.width + rect_x as u32;
                    chunk_entries.push((at, entry));
                }
            }
            // Walked in chart order; stored in placed-rect order.
            if chunk.transposed {
                chunk_entries.sort_unstable_by_key(|&(at, _)| at);
            }
            entries.push((position, slot, chunk_entries));
        }
        LightBake {
            entries,
            steps: texels.steps.map(|scan| ChartSteps {
                chart: self.face,
                pairs: scan.pairs as usize,
                worst_difference: scan.worst_difference,
                first: scan.first,
                position: scan.position,
            }),
            detector: Duration::ZERO,
        }
    }

    /// The face's chunk results, parallel to the chunk indices it was given,
    /// from its lights' bakes in any order: each fills its own slots.
    pub(super) fn into_chunks(
        self,
        bakes: impl IntoIterator<Item = LightBake>,
    ) -> Vec<ChunkBakeResult> {
        let mut entries: Vec<Vec<SlotEntries>> = self
            .chunks
            .iter()
            .map(|chunk| vec![Vec::new(); chunk.lights.len()])
            .collect();
        for bake in bakes {
            for (position, slot, chunk_entries) in bake.entries {
                entries[position][slot] = chunk_entries;
            }
        }
        self.chunks
            .into_iter()
            .zip(entries)
            .map(|(chunk, entries)| chunk.into_result(entries))
            .collect()
    }
}
