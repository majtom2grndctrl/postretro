// Local-edit locality of the probe-point bakes: the SH deltas (ids 27, 41, 45), the
// direct SH volume (id 35) and both billboard scatters (ids 47, 48). Every entry whose
// recorded inputs exclude an edit hits, every other re-bakes, and warm equals cold.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::HashSet;

use bvh::bvh::Bvh;
use glam::{DVec3, Vec3};
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::texture_names::TextureNamesSection;

use crate::animated_direct_sh_bake::{
    ANIMATED_DIRECT_DELTA_SH_STAGE, AnimatedDirectShBakeInputs,
    bake_animated_direct_sh_delta_volumes_controlled_with_tally,
};
use crate::bake_control::BakeControl;
use crate::billboard_direct_scatter_bake::{
    ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID, BILLBOARD_DIRECT_SCATTER_STAGE_ID,
    BillboardDirectScatterBakeInputs,
    bake_animated_billboard_direct_scatter_delta_volumes_with_tally,
    bake_billboard_direct_scatter_volume_with_tally,
};
use crate::bvh_build::{BvhPrimitive, build_bvh};
use crate::cache::StageCache;
use crate::delta_drop_policy::ScriptMutableDescriptorSlots;
use crate::delta_sh_bake::{
    DeltaBakeInputs, INDIRECT_DELTA_SH_STAGE_ID, bake_delta_sh_volumes_controlled_with_tally,
};
use crate::delta_sh_cache::ProbeEntryTally;
use crate::direct_sh_bake::{
    DIRECT_SH_DELTA_STAGE, DIRECT_SH_STAGE_ID, DirectBakeInputs,
    bake_direct_sh_delta_volumes_controlled_with_tally, bake_direct_sh_volume_with_tally,
};
use crate::geometry::{FaceIndexRange, GeometryResult, StableFaceId};
use crate::light_namespaces::{AlphaLightsNs, AnimatedBakedLights, StaticBakedLights};
use crate::map_data::{FalloffModel, LightType, MapLight, ShadowType};
use crate::partition::{Aabb, BspLeaf, BspTree};
use crate::sh_bake::{ShBakeCtx, ShConfig, probe_grid_layout};
use crate::texel_footprint::NO_EMBEDDED_EMITTERS;

/// A quad facing +Y at height `y` over `[x, x + w] × [z, z + d]`.
pub(crate) fn floor(x: f32, z: f32, w: f32, d: f32, y: f32) -> Vec<Vec3> {
    [[x, y, z], [x, y, z + d], [x + w, y, z + d], [x + w, y, z]]
        .into_iter()
        .map(Vec3::from)
        .collect()
}

/// Hand geometry over `polygons`, each face's stable id taken from its
/// corners as extraction takes it from the fragment: an edit changes only
/// the edited face's id, and renumbering changes none.
pub(crate) fn geometry_of(polygons: &[Vec<Vec3>]) -> GeometryResult {
    let (mut vertices, mut indices, mut faces, mut ranges, mut ids) =
        (vec![], vec![], vec![], vec![], vec![]);
    for polygon in polygons {
        let base = vertices.len() as u32;
        vertices.extend(polygon.iter().map(|p| {
            Vertex::new(
                p.to_array(),
                [0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 0.0, 0.0],
                true,
                [0.0, 0.0],
                0,
            )
        }));
        let index_offset = indices.len() as u32;
        for k in 1..polygon.len() as u32 - 1 {
            indices.extend([base, base + k, base + k + 1]);
        }
        faces.push(FaceMeta {
            leaf_index: 0,
            texture_index: 0,
        });
        ranges.push(FaceIndexRange {
            index_offset,
            index_count: indices.len() as u32 - index_offset,
        });
        let mut hasher = blake3::Hasher::new();
        for corner in polygon {
            for c in corner.to_array() {
                hasher.update(&c.to_le_bytes());
            }
        }
        ids.push(StableFaceId {
            geometry: u128::from_le_bytes(hasher.finalize().as_bytes()[..16].try_into().unwrap()),
            variant: 0,
        });
    }
    GeometryResult {
        geometry: GeometrySection {
            vertices,
            indices,
            faces,
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: ranges,
        face_ids: ids,
        see_through: Vec::new(),
        sky: Default::default(),
    }
}

/// Room A: a 6 m floor under a 1 m crate top at `crate_y`; room B: a 6 m
/// floor 30 m east. Each room holds one static and one animated light whose
/// reach holds that room alone. `prefix` faces come first, renumbering the
/// rest.
pub(crate) fn two_rooms(crate_y: f32, prefix: &[Vec<Vec3>]) -> Scene {
    let mut polygons = prefix.to_vec();
    polygons.extend([
        floor(0.0, 0.0, 6.0, 6.0, 0.0),
        floor(2.0, 2.0, 1.0, 1.0, crate_y),
        floor(30.0, 0.0, 6.0, 6.0, 0.0),
    ]);
    Scene::of(geometry_of(&polygons))
}

/// A far face, 11 m past light A's reach and 14 m short of light B's, 4 m
/// below every other face's z: one affinity brick of bounds growth on the
/// low side.
pub(crate) fn far_face() -> Vec<Vec3> {
    floor(15.0, -4.0, 1.0, 0.5, 0.0)
}

pub(crate) fn point(origin: [f64; 3]) -> MapLight {
    MapLight {
        origin: DVec3::from(origin),
        carrier: String::new(),
        light_type: LightType::Point,
        intensity: 1.0,
        color: [1.0, 0.9, 0.8],
        falloff_model: FalloffModel::Linear,
        falloff_range: 6.0,
        light_size: 0.3,
        angular_diameter: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        animation: None,
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: vec![],
        shadow_type: ShadowType::StaticLightMap,
        area: None,
    }
}

/// Static A, static B, animated A, animated B.
fn lights() -> Vec<MapLight> {
    let animated = |origin| {
        let mut light = point(origin);
        light.animation = Some(crate::map_data::animated_light_placeholder(true));
        light
    };
    vec![
        point([3.5, 3.0, 3.5]),
        point([33.0, 3.0, 3.0]),
        animated([4.0, 2.5, 3.0]),
        animated([32.5, 2.5, 3.5]),
    ]
}

pub(crate) struct Scene {
    pub(crate) geometry: GeometryResult,
    pub(crate) bvh: Bvh<f32, 3>,
    pub(crate) primitives: Vec<BvhPrimitive>,
    pub(crate) tree: BspTree,
    pub(crate) exterior: HashSet<usize>,
}

impl Scene {
    /// A scene over `geometry`, one open leaf holding every probe.
    pub(crate) fn of(geometry: GeometryResult) -> Self {
        let (bvh, primitives, _) = build_bvh(&geometry).expect("bvh");
        let tree = BspTree {
            nodes: Vec::new(),
            leaves: vec![BspLeaf {
                face_indices: Vec::new(),
                bounds: Aabb {
                    min: DVec3::splat(-1000.0),
                    max: DVec3::splat(1000.0),
                },
                is_solid: false,
                defining_planes: Vec::new(),
            }],
        };
        Self {
            geometry,
            bvh,
            primitives,
            tree,
            exterior: HashSet::new(),
        }
    }
}

/// Every probe-point section's bytes, and each stage's entry tally, in the
/// order of [`STAGES`].
struct Bake {
    sections: [Vec<u8>; 6],
    tallies: [ProbeEntryTally; 6],
    /// The grid's first lattice coordinate.
    lattice_min: [i32; 3],
    /// Each delta section's CSR light list: ids 27, 41, 45.
    csr_lights: [Vec<u32>; 3],
}

/// The six probe-point stages, as [`Bake`] orders them.
const STAGES: [&str; 6] = [
    INDIRECT_DELTA_SH_STAGE_ID,
    DIRECT_SH_STAGE_ID,
    DIRECT_SH_DELTA_STAGE.id,
    ANIMATED_DIRECT_DELTA_SH_STAGE.id,
    BILLBOARD_DIRECT_SCATTER_STAGE_ID,
    ANIMATED_BILLBOARD_DIRECT_SCATTER_STAGE_ID,
];

fn bake(scene: &Scene, lights: &[MapLight], cache: Option<&StageCache>) -> Bake {
    let static_lights = StaticBakedLights::from_lights(lights);
    let animated_lights = AnimatedBakedLights::from_lights(lights);
    let alpha_lights = AlphaLightsNs::from_lights(lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &scene.bvh,
        primitives: &scene.primitives,
        geometry: &scene.geometry,
        tree: &scene.tree,
        exterior_leaves: &scene.exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let config = ShConfig { probe_spacing: 1.0 };
    let control = BakeControl::unrestricted();

    let indirect_inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &scene.bvh,
        primitives: &scene.primitives,
        geometry: &scene.geometry,
        tree: &scene.tree,
        exterior_leaves: &scene.exterior,
        portals: &[],
        animated_lights: &animated_lights,
    };
    let (indirect, indirect_tally) = bake_delta_sh_volumes_controlled_with_tally(
        &indirect_inputs,
        &indirect_inputs.own_flood(&config),
        &config,
        cache,
        &control,
    );
    let indirect = indirect.expect("animated lights bake id 27");
    let direct_inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &NO_EMBEDDED_EMITTERS,
    };
    let (volume, volume_tally) = bake_direct_sh_volume_with_tally(
        &direct_inputs,
        &direct_inputs.own_grid(&config),
        &config,
        cache,
        &control,
    );
    let (direct, direct_tally) = bake_direct_sh_delta_volumes_controlled_with_tally(
        &direct_inputs,
        &direct_inputs.own_grid(&config),
        &config,
        &alpha_lights,
        &EntityShadowLightsSection {
            light_indices: vec![0, 1],
        },
        cache,
        &control,
    );
    let (direct, _) = direct.expect("selected static lights bake id 41");
    let animated_inputs = AnimatedDirectShBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        animated_lights: &animated_lights,
        mutable_descriptors: &ScriptMutableDescriptorSlots::empty(animated_lights.len()),
        embedded_emitters: &NO_EMBEDDED_EMITTERS,
    };
    let (animated, animated_tally) = bake_animated_direct_sh_delta_volumes_controlled_with_tally(
        &animated_inputs,
        &animated_inputs.own_grid(&config),
        &config,
        cache,
        &control,
    );
    let animated = animated.expect("animated lights bake id 45");
    let scatter_inputs = BillboardDirectScatterBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        animated_lights: &animated_lights,
        static_embedded_emitters: &NO_EMBEDDED_EMITTERS,
        animated_embedded_emitters: &NO_EMBEDDED_EMITTERS,
    };
    let (scatter, scatter_tally) = bake_billboard_direct_scatter_volume_with_tally(
        &scatter_inputs,
        &scatter_inputs.own_grid(&config),
        &config,
        true,
        cache,
        &control,
    )
    .expect("static lights bake id 47");
    let (animated_scatter, animated_scatter_tally) =
        bake_animated_billboard_direct_scatter_delta_volumes_with_tally(
            &scatter_inputs,
            &scatter_inputs.own_grid(&config),
            &config,
            &animated,
            cache,
            &control,
        )
        .expect("animated lights bake id 48");
    Bake {
        sections: [
            indirect.to_bytes(),
            volume.to_bytes(),
            direct.to_bytes(),
            animated.try_to_bytes().expect("id 45 codec"),
            scatter.to_bytes(),
            animated_scatter.to_bytes(),
        ],
        tallies: [
            indirect_tally,
            volume_tally,
            direct_tally,
            animated_tally,
            scatter_tally,
            animated_scatter_tally,
        ],
        lattice_min: probe_grid_layout(&sh_ctx, &config).lattice_min,
        csr_lights: [
            indirect.affinity_lights,
            direct.affinity_lights,
            animated.affinity_lights,
        ],
    }
}

/// Each warm section equals its cold section byte for byte.
fn assert_warm_equals_cold(warm: &Bake, cold: &Bake) {
    for (stage, (warm, cold)) in STAGES.iter().zip(warm.sections.iter().zip(&cold.sections)) {
        assert!(warm == cold, "{stage}: warm equals cold");
    }
}

/// CSR entries of light `light` in a delta section's light list.
fn entries_of(lights: &[u32], light: u32) -> usize {
    lights.iter().filter(|&&entry| entry == light).count()
}

// L2: a face added ahead of every other, far from any light, renumbers every
// face and grows the bounds by one affinity brick (four probes) on the low z
// side, which moves the grid's snapped low edge by that brick: every linear
// probe and cell index shifts. It moves no probe and no light's reach
// geometry, so every entry of all six stages hits, and the warm build equals a
// cold build of the edited scene. No probe-point key reads the SH hierarchy's
// grid-local node pairing, which the shifted edge re-pairs.
#[test]
fn a_far_face_added_ahead_growing_the_low_bound_hits_every_probe_point_entry() {
    let lights = lights();
    let dir = tempfile::tempdir().expect("cache dir");
    let cache = StageCache::new(dir.path()).expect("cache");
    let baseline = bake(&two_rooms(1.0, &[]), &lights, Some(&cache));
    assert!(
        baseline.tallies.iter().all(|tally| tally.misses > 0),
        "the baseline build fills every stage"
    );

    let edited = two_rooms(1.0, &[far_face()]);
    let warm = bake(&edited, &lights, Some(&cache));
    let cold = bake(&edited, &lights, None);
    assert_warm_equals_cold(&warm, &cold);
    for (stage, tally) in STAGES.iter().zip(&warm.tallies) {
        assert_eq!(tally.misses, 0, "{stage}: every entry hits");
        assert!(tally.hits > 0, "{stage}: the stage has entries");
    }
    assert_eq!(
        warm.lattice_min,
        [
            baseline.lattice_min[0],
            baseline.lattice_min[1],
            baseline.lattice_min[2] - 4
        ],
        "the grid's low z edge moved by one brick"
    );
}

// L9 (SH deltas): a brush edit inside room A's lights' reach re-bakes exactly
// their id-27, id-41 and id-45 entries; room B's lights' entries hit, and the
// warm build equals cold.
#[test]
fn a_brush_edit_in_one_lights_reach_rebakes_only_that_lights_sh_delta_entries() {
    let (warm, cold, accesses) = crate_edit_builds();
    assert_warm_equals_cold(&warm, &cold);

    // Id 27 caches per (cell, light): animated light A's entries re-bake.
    let [indirect, direct, animated] = &warm.csr_lights;
    assert_eq!(
        warm.tallies[0],
        ProbeEntryTally {
            hits: entries_of(indirect, 1),
            misses: entries_of(indirect, 0),
        },
        "id 27: only animated light A's entries re-bake"
    );
    assert_eq!(
        (accesses[0].writes, accesses[0].read_hits),
        (entries_of(indirect, 0), entries_of(indirect, 1)),
        "id 27: one write per re-baked entry, one hit per kept one"
    );
    // Ids 41 and 45 cache per light: light A re-bakes, light B hits.
    for (stage, lights) in [(2, direct), (3, animated)] {
        assert_eq!(
            warm.tallies[stage],
            ProbeEntryTally {
                hits: entries_of(lights, 1),
                misses: entries_of(lights, 0),
            },
            "{}: only light A's entries re-bake",
            STAGES[stage]
        );
        assert_eq!(
            (accesses[stage].writes, accesses[stage].read_hits),
            (1, 1),
            "{}: light A's entry re-bakes, light B's hits",
            STAGES[stage]
        );
    }
}

// L11 (id 35 and scatter): the same edit re-bakes only the id-35, id-47 and
// id-48 entries whose recorded inputs it touches — room A's lights' — and
// every other hits; the warm build equals cold.
#[test]
fn a_brush_edit_in_one_lights_reach_rebakes_only_that_lights_direct_and_scatter_entries() {
    let (warm, cold, accesses) = crate_edit_builds();
    assert_warm_equals_cold(&warm, &cold);
    for stage in [1, 4, 5] {
        let tally = warm.tallies[stage];
        assert!(
            tally.hits > 0 && tally.misses > 0,
            "{}: some entries hit and some re-bake: {tally:?}",
            STAGES[stage]
        );
        assert_eq!(
            (accesses[stage].writes, accesses[stage].read_hits),
            (1, 1),
            "{}: light A's entry re-bakes, light B's hits",
            STAGES[stage]
        );
    }
}

/// Room A's floor under a ceiling 4 m up, and room B's open one. `sky`:
/// whether the ceiling's texture shows a sky.
fn under_a_ceiling(sky: bool) -> Scene {
    let mut geometry = geometry_of(&[
        floor(0.0, 0.0, 6.0, 6.0, 0.0),
        floor(0.0, 0.0, 6.0, 6.0, 4.0),
        floor(30.0, 0.0, 6.0, 6.0, 0.0),
    ]);
    geometry.texture_names.names = vec!["wall".to_owned(), "roof".to_owned()];
    geometry.geometry.faces[1].texture_index = 1;
    if sky {
        crate::ray_traversal::flag_sky_faces(&mut geometry, |name| name == "roof");
    }
    Scene::of(geometry)
}

// A ceiling's texture gains a sky, or loses it, and no brush moves. Every
// stage a sun's light reaches re-bakes and equals a cold build; id 41 holds
// point lights alone, to which a sky face is a wall either way, and hits.
#[test]
fn a_ceiling_gaining_or_losing_its_sky_rebakes_every_entry_a_sun_reaches() {
    let sun = |animated: bool| {
        let mut light = point([0.0; 3]);
        light.light_type = LightType::Directional;
        light.cone_direction = Some([0.0, -1.0, 0.0]);
        light.light_size = 0.0;
        light.animation = animated.then(|| crate::map_data::animated_light_placeholder(true));
        light
    };
    let mut lights = lights();
    lights.extend([sun(false), sun(true)]);
    for before in [false, true] {
        let dir = tempfile::tempdir().expect("cache dir");
        let cache = StageCache::new(dir.path()).expect("cache");
        let baseline = bake(&under_a_ceiling(before), &lights, Some(&cache));
        let edited = under_a_ceiling(!before);
        let warm = bake(&edited, &lights, Some(&cache));
        let cold = bake(&edited, &lights, None);
        assert_warm_equals_cold(&warm, &cold);
        for (stage, name) in STAGES.iter().enumerate() {
            let suns = *name != DIRECT_SH_DELTA_STAGE.id;
            assert_eq!(
                cold.sections[stage] != baseline.sections[stage],
                suns,
                "{name}: the ceiling's sky, was {before}"
            );
            assert_eq!(
                warm.tallies[stage].misses > 0,
                suns,
                "{name}: {:?}",
                warm.tallies[stage]
            );
        }
    }
}

/// A baseline build of the two rooms, then the crate top in room A raised
/// 0.5 m: the warm build, a cold build of the edit, and each stage's cache
/// accesses during the warm build.
fn crate_edit_builds() -> (Bake, Bake, Vec<crate::cache::CacheTestAccess>) {
    let lights = lights();
    let dir = tempfile::tempdir().expect("cache dir");
    let cache = StageCache::new(dir.path()).expect("cache");
    bake(&two_rooms(1.0, &[]), &lights, Some(&cache));
    cache.clear_test_accesses();
    let edited = two_rooms(1.5, &[]);
    let warm = bake(&edited, &lights, Some(&cache));
    let accesses = STAGES
        .iter()
        .map(|stage| cache.test_access(stage))
        .collect();
    let cold = bake(&edited, &lights, None);
    (warm, cold, accesses)
}
