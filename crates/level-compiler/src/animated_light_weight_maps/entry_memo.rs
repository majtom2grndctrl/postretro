// Per-(face, light) weight-map entries: one animated light's chart-relative weights and
// texel-step scan on one face, keyed on the stable inputs that bake reads.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//
// A (face, light) bake reads the face's chart (its frame, by stable face id), the texels
// the light's chunks cover there, the cut map around a cut face (the step scan's pair
// ownership), the light, its embedded-emitter flag, the bake parameters, and geometry:
// shadow segments from the chart's footprints to the emitter, and the clip, lead-in and
// step-scan segments beside the chart. Every such segment lies inside the light's
// influence bound (as the lightmap partition's reach) and inside the box around the
// chart's footprints and the emitter, so the key folds the triangles whose bake-tree
// boxes meet both, by stable id. Placement, the chunk split, light and face indices and
// the atlas layout reach no key: the payload is chart-relative and is placed through the
// current chunks on load, so a placement shift elsewhere re-traces nothing.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use glam::{DVec3, Vec3};

use super::face_bake::{FaceSetup, LightBake, LightTexels, StepScan, TexelWeight};
use super::{STAGE_VERSION, WEIGHT_EPSILON, WeightMapInputs};
use crate::affinity_grid::AABB_PADDING_METERS;
use crate::cache::{CacheKey, StageCache};
use crate::lightmap_layer::{
    chart_frame_digest, chart_texel_bounds, geometry_world_aabb, influence_box_f32, outward_f32_box,
};
use crate::map_data::LightType;
use crate::reach_geometry::{TriangleBox, primitive_boxes, reach_digest};
use crate::reporter::UnitKind;
use crate::texel_footprint::{ClipReach, ProbeEarlyOut, TexelFrame};
use crate::texel_step_detector::CutSites;

/// Stage id of one (face, animated light) weight-map entry.
pub(crate) const WEIGHT_MAP_ENTRY_STAGE_ID: &str = "animated_lm_weight_map_entry";
/// Bump when the face bake, its scan, the key's inputs or the payload
/// change. The whole-section `STAGE_VERSION` folds in too.
///
/// 2: transcendentals come from `bake_math` (libm), so every OS bakes the same bits.
pub(crate) const WEIGHT_MAP_ENTRY_STAGE_VERSION: u32 = 2;

/// Payload layout marker.
const ENTRY_MAGIC: u32 = 0x4D57_4131; // "1AWM"

/// How one light's (face, light) entries were reached this build.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeightMapEntryTally {
    pub served: usize,
    pub baked: usize,
}

/// Per animated light, by position in the bake's light list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WeightMapEntryCounts {
    pub per_light: Vec<WeightMapEntryTally>,
}

impl WeightMapEntryCounts {
    pub fn total(&self) -> WeightMapEntryTally {
        self.per_light
            .iter()
            .fold(WeightMapEntryTally::default(), |sum, tally| {
                WeightMapEntryTally {
                    served: sum.served + tally.served,
                    baked: sum.baked + tally.baked,
                }
            })
    }
}

/// The (face, light) memo over one bake's inputs.
pub(super) struct EntryMemo<'a> {
    cache: &'a StageCache,
    /// The bake-wide key prefix: parameters and versions.
    prefix: [u8; 32],
    /// Per light: blake3 over its fields and embedded-emitter flag.
    lights: Vec<[u8; 32]>,
    /// Per light: the bake-tree primitives meeting its widest influence
    /// bound, the candidates each (face, light) reach filters.
    light_prims: Vec<Vec<u32>>,
    world_aabb: (DVec3, DVec3),
    /// Per light: a sun's reach digest, the same on every face, taken once.
    sun_reach: Vec<OnceLock<[u8; 32]>>,
    served: Vec<AtomicUsize>,
    baked: Vec<AtomicUsize>,
}

impl<'a> EntryMemo<'a> {
    /// `early_out` is each light's footprint early-out, by position in
    /// `inputs.lights`; `setups` every face the bake covers.
    pub(super) fn new(
        cache: &'a StageCache,
        inputs: &WeightMapInputs<'_>,
        setups: &[FaceSetup<'_>],
        early_out: impl Fn(usize) -> ProbeEarlyOut,
    ) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro animated weight map entry v1\0");
        hasher.update(&STAGE_VERSION.to_le_bytes());
        hasher.update(&inputs.area_sample_count.to_le_bytes());
        hasher.update(&[u8::from(inputs.penumbra_floor)]);
        hasher.update(&inputs.step_threshold.to_bits().to_le_bytes());
        hasher.update(&WEIGHT_EPSILON.to_bits().to_le_bytes());
        hasher.update(&crate::ray_traversal::TRACER_EPOCH.to_le_bytes());
        let prefix = *hasher.finalize().as_bytes();

        let lights = inputs
            .lights
            .iter()
            .enumerate()
            .map(|(index, light)| {
                let mut hasher = blake3::Hasher::new();
                hasher.update(b"postretro animated weight map light v1\0");
                hasher.update(&postcard::to_allocvec(light).expect("postcard serialize light"));
                hasher.update(&[match early_out(index) {
                    ProbeEarlyOut::Agreed => 0,
                    ProbeEarlyOut::Blocked => 1,
                    ProbeEarlyOut::Off => 2,
                }]);
                *hasher.finalize().as_bytes()
            })
            .collect();

        let world_aabb = geometry_world_aabb(inputs.geometry);
        // Each light's widest footprint pad among the faces it bakes on.
        let mut radius = vec![0.0f32; inputs.lights.len()];
        if inputs.penumbra_floor {
            for setup in setups {
                let face_radius = TexelFrame::for_chart(setup.chart).radius();
                for &light in &setup.lights {
                    radius[light as usize] = radius[light as usize].max(face_radius);
                }
            }
        }
        let light_prims = inputs
            .lights
            .iter()
            .zip(&radius)
            .map(|(light, &radius)| {
                let (min, max) = influence_box_f32(light, world_aabb, radius);
                primitives_meeting(inputs, 0..inputs.primitives.len() as u32, min, max)
            })
            .collect();
        let counters = || {
            (0..inputs.lights.len())
                .map(|_| AtomicUsize::new(0))
                .collect()
        };
        Self {
            cache,
            prefix,
            lights,
            light_prims,
            world_aabb,
            sun_reach: (0..inputs.lights.len()).map(|_| OnceLock::new()).collect(),
            served: counters(),
            baked: counters(),
        }
    }

    /// The (face, light) entry's key input.
    fn key_input(
        &self,
        inputs: &WeightMapInputs<'_>,
        sites: &CutSites<'_>,
        setup: &FaceSetup<'_>,
        light: u32,
    ) -> [u8; 32] {
        let chart = setup.chart;
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.prefix);
        hasher.update(&self.lights[light as usize]);
        let id = inputs.geometry.face_id(setup.face);
        hasher.update(&id.geometry.to_le_bytes());
        hasher.update(&id.variant.to_le_bytes());
        hasher.update(&chart_frame_digest(chart).to_le_bytes());
        let mut spans: Vec<[i32; 4]> = setup.light_spans(light).collect();
        spans.sort_unstable();
        spans.dedup();
        hasher.update(&(spans.len() as u32).to_le_bytes());
        for span in spans {
            for bound in span {
                hasher.update(&bound.to_le_bytes());
            }
        }
        let cut = sites.chart_key_bytes(setup.face);
        hasher.update(&(cut.len() as u32).to_le_bytes());
        hasher.update(&cut);
        let reach = if inputs.lights[light as usize].light_type == LightType::Directional {
            *self.sun_reach[light as usize]
                .get_or_init(|| reach_digest(&self.reach(inputs, setup, light)))
        } else {
            reach_digest(&self.reach(inputs, setup, light))
        };
        hasher.update(&reach);
        *hasher.finalize().as_bytes()
    }

    /// The triangles a (face, light) bake can read, sorted by stable id:
    /// those whose bake-tree box meets both the light's influence bound
    /// (padded by this chart's footprint) and the box holding the chart's
    /// footprints, its clip pre-pass and the emitter. A sun's segments leave
    /// the world, so its box is its influence bound alone: the world.
    fn reach(
        &self,
        inputs: &WeightMapInputs<'_>,
        setup: &FaceSetup<'_>,
        light: u32,
    ) -> Vec<TriangleBox> {
        let map_light = &inputs.lights[light as usize];
        let chart = setup.chart;
        let radius = if inputs.penumbra_floor {
            TexelFrame::for_chart(chart).radius()
        } else {
            0.0
        };
        let (mut min, mut max) = influence_box_f32(map_light, self.world_aabb, radius);
        if map_light.light_type != LightType::Directional {
            let pad = Vec3::splat(AABB_PADDING_METERS);
            let query = ClipReach::query_box(chart);
            let mut lo = Vec3::new(query.min.x, query.min.y, query.min.z);
            let mut hi = Vec3::new(query.max.x, query.max.y, query.max.z);
            if let Some((texel_min, texel_max)) = chart_texel_bounds(chart) {
                lo = lo.min(texel_min);
                hi = hi.max(texel_max);
            }
            let (centre, emitter_radius) = map_light.emitter_sphere();
            let (emitter_min, emitter_max) = outward_f32_box(
                centre - DVec3::splat(emitter_radius),
                centre + DVec3::splat(emitter_radius),
            );
            lo = lo.min(Vec3::from(emitter_min)) - pad;
            hi = hi.max(Vec3::from(emitter_max)) + pad;
            for axis in 0..3 {
                min[axis] = min[axis].max(lo[axis]);
                max[axis] = max[axis].min(hi[axis]);
            }
        }
        if (0..3).any(|axis| min[axis] > max[axis]) {
            return Vec::new();
        }
        let prims = primitives_meeting(
            inputs,
            self.light_prims[light as usize].iter().copied(),
            min,
            max,
        );
        let mut out: Vec<TriangleBox> = prims
            .into_iter()
            .flat_map(|prim| primitive_boxes(inputs.geometry, &inputs.primitives[prim as usize]))
            .collect();
        out.sort_unstable_by_key(|t| t.id);
        out.dedup_by_key(|t| t.id);
        out
    }

    /// `light`'s bake on `setup`'s face, served from its entry or traced
    /// and filed, with the entry's key input and how it was produced.
    pub(super) fn bake_or_load(
        &self,
        inputs: &WeightMapInputs<'_>,
        sites: &CutSites<'_>,
        setup: &FaceSetup<'_>,
        light: u32,
        early_out: ProbeEarlyOut,
    ) -> (LightBake, [u8; 32], UnitKind) {
        let key_input = self.key_input(inputs, sites, setup, light);
        let key = weight_map_entry_cache_key(&key_input);
        let served = self
            .cache
            .get(&key)
            .and_then(|bytes| decode(&bytes))
            .filter(|texels| holds_only_covered(setup, light, texels));
        if let Some(texels) = served {
            self.served[light as usize].fetch_add(1, Ordering::Relaxed);
            return (
                setup.place_light(light, &texels),
                key_input,
                UnitKind::Cached,
            );
        }
        let (texels, detector) = setup.trace_light(inputs, sites, light, early_out);
        self.cache.put(&key, &encode(&texels));
        self.baked[light as usize].fetch_add(1, Ordering::Relaxed);
        let mut bake = setup.place_light(light, &texels);
        bake.detector = detector;
        (bake, key_input, UnitKind::Fresh)
    }

    pub(super) fn counts(&self) -> WeightMapEntryCounts {
        WeightMapEntryCounts {
            per_light: self
                .served
                .iter()
                .zip(&self.baked)
                .map(|(served, baked)| WeightMapEntryTally {
                    served: served.load(Ordering::Relaxed),
                    baked: baked.load(Ordering::Relaxed),
                })
                .collect(),
        }
    }
}

/// The (face, light) entry key for key input `input`.
pub(crate) fn weight_map_entry_cache_key(input: &[u8; 32]) -> CacheKey {
    CacheKey::new(
        WEIGHT_MAP_ENTRY_STAGE_ID,
        WEIGHT_MAP_ENTRY_STAGE_VERSION,
        input,
    )
}

/// The primitives among `candidates` whose bake-tree box overlaps the
/// world box `[min, max]`, in candidate order: the same inclusive test the
/// lightmap's reach geometry applies.
fn primitives_meeting(
    inputs: &WeightMapInputs<'_>,
    candidates: impl IntoIterator<Item = u32>,
    min: [f32; 3],
    max: [f32; 3],
) -> Vec<u32> {
    candidates
        .into_iter()
        .filter(|&index| {
            let prim = &inputs.primitives[index as usize];
            prim.index_count != 0
                && (0..3).all(|axis| {
                    prim.aabb_max[axis] >= min[axis] && prim.aabb_min[axis] <= max[axis]
                })
        })
        .collect()
}

/// Whether every stored texel lies in a span the light's chunks cover here,
/// as any entry the current key names must.
fn holds_only_covered(setup: &FaceSetup<'_>, light: u32, texels: &LightTexels) -> bool {
    let spans: Vec<[i32; 4]> = setup.light_spans(light).collect();
    texels.texels.iter().all(|texel| {
        let (x, y) = (texel.x as i32, texel.y as i32);
        spans
            .iter()
            .any(|&[x0, x1, y0, y1]| (x0..x1).contains(&x) && (y0..y1).contains(&y))
    })
}

fn encode(texels: &LightTexels) -> Vec<u8> {
    let mut out = Vec::with_capacity(16 + texels.texels.len() * 16 + 32);
    let mut push = |word: u32| out.extend_from_slice(&word.to_le_bytes());
    push(ENTRY_MAGIC);
    push(texels.texels.len() as u32);
    for texel in &texels.texels {
        push(texel.x);
        push(texel.y);
        push(texel.weight.to_bits());
        push(u32::from(texel.direction_oct[0]) | (u32::from(texel.direction_oct[1]) << 16));
    }
    match texels.steps {
        None => push(0),
        Some(steps) => {
            push(1);
            push(steps.pairs as u32);
            push((steps.pairs >> 32) as u32);
            push(steps.worst_difference.to_bits());
            push(steps.first[0]);
            push(steps.first[1]);
            for c in steps.position.to_array() {
                push(c.to_bits());
            }
        }
    }
    out
}

/// `None` unless `bytes` is exactly one well-formed payload, texels strictly
/// ascending by `(y, x)`.
fn decode(bytes: &[u8]) -> Option<LightTexels> {
    let (chunks, tail) = bytes.as_chunks::<4>();
    let mut words = chunks.iter().map(|chunk| u32::from_le_bytes(*chunk));
    if !tail.is_empty() || words.next()? != ENTRY_MAGIC {
        return None;
    }
    let count = words.next()? as usize;
    let mut texels = Vec::with_capacity(count.min(bytes.len() / 16));
    for _ in 0..count {
        let (x, y, weight, direction) =
            (words.next()?, words.next()?, words.next()?, words.next()?);
        texels.push(TexelWeight {
            x,
            y,
            weight: f32::from_bits(weight),
            direction_oct: [direction as u16, (direction >> 16) as u16],
        });
    }
    let steps = match words.next()? {
        0 => None,
        1 => {
            let pairs = u64::from(words.next()?) | (u64::from(words.next()?) << 32);
            let worst_difference = f32::from_bits(words.next()?);
            let first = [words.next()?, words.next()?];
            let position = Vec3::new(
                f32::from_bits(words.next()?),
                f32::from_bits(words.next()?),
                f32::from_bits(words.next()?),
            );
            Some(StepScan {
                pairs,
                worst_difference,
                first,
                position,
            })
        }
        _ => return None,
    };
    let ordered = texels
        .windows(2)
        .all(|pair| (pair[0].y, pair[0].x) < (pair[1].y, pair[1].x));
    (words.next().is_none() && ordered).then_some(LightTexels { texels, steps })
}
