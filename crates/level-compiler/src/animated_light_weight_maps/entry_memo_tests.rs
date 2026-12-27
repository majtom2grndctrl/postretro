// The (face, light) weight-map entries: an edit in one animated light's reach re-bakes only
// that light's entries whose reach box holds it, a far face added ahead renumbers every face
// and shifts the atlas placements yet serves every entry, and every warm section and
// texel-step report equals the cold one.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use glam::{DVec3, Vec3};
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::texture_names::TextureNamesSection;

use super::entry_memo::{WeightMapEntryCounts, WeightMapEntryTally};
use super::*;
use crate::animated_light_chunks::build_placed_animated_light_chunks;
use crate::bvh_build::build_bvh;
use crate::geometry::{FaceIndexRange, GeometryResult, StableFaceId};
use crate::light_namespaces::{AnimatedBakedLights, StaticBakedLights};
use crate::lightmap_bake::prepare_atlas;
use crate::map_data::{FalloffModel, LightAnimation, LightType, ShadowType};
use crate::texel_step_detector::TEXEL_STEP_THRESHOLD;

const DENSITY: f32 = 0.25;

/// What the scene holds besides its two rooms.
#[derive(Clone, Copy, Default)]
struct Edit {
    /// A 1 m crate on room A's floor, 1.5 m past its light toward +x: inside
    /// the floor's reach box, outside the west wall's.
    crate_in_a: bool,
    /// A 20 m floor far east of both rooms, written ahead of every other
    /// face: every face renumbers, and its large chart packs first.
    far_face_ahead: bool,
}

/// An up-facing quad at height `y` over `[x, x + w] × [z, z + d]`.
fn floor(x: f32, z: f32, w: f32, d: f32, y: f32) -> (Vec<Vec3>, Vec3) {
    let corners = [[x, y, z], [x, y, z + d], [x + w, y, z + d], [x + w, y, z]];
    (corners.into_iter().map(Vec3::from).collect(), Vec3::Y)
}

/// A wall in the plane `x`, facing +x, over `z` 0–6 and `y` 0–3.
fn west_wall(x: f32) -> (Vec<Vec3>, Vec3) {
    let corners = [[x, 0.0, 0.0], [x, 3.0, 0.0], [x, 3.0, 6.0], [x, 0.0, 6.0]];
    (corners.into_iter().map(Vec3::from).collect(), Vec3::X)
}

/// A solid box's top and four sides over `[a, b]`.
fn crate_faces(a: Vec3, b: Vec3) -> Vec<(Vec<Vec3>, Vec3)> {
    let v = Vec3::new;
    vec![
        (
            vec![
                v(a.x, b.y, a.z),
                v(a.x, b.y, b.z),
                v(b.x, b.y, b.z),
                v(b.x, b.y, a.z),
            ],
            Vec3::Y,
        ),
        (
            vec![
                v(a.x, a.y, a.z),
                v(a.x, a.y, b.z),
                v(a.x, b.y, b.z),
                v(a.x, b.y, a.z),
            ],
            Vec3::NEG_X,
        ),
        (
            vec![
                v(b.x, a.y, b.z),
                v(b.x, a.y, a.z),
                v(b.x, b.y, a.z),
                v(b.x, b.y, b.z),
            ],
            Vec3::X,
        ),
        (
            vec![
                v(b.x, a.y, a.z),
                v(a.x, a.y, a.z),
                v(a.x, b.y, a.z),
                v(b.x, b.y, a.z),
            ],
            Vec3::NEG_Z,
        ),
        (
            vec![
                v(a.x, a.y, b.z),
                v(b.x, a.y, b.z),
                v(b.x, b.y, b.z),
                v(a.x, b.y, b.z),
            ],
            Vec3::Z,
        ),
    ]
}

/// Hand geometry over `polygons`, each face's stable id taken from its
/// corners, as extraction takes it from the fragment: an edit changes only
/// the edited faces' ids, and renumbering changes none.
fn geometry_of(polygons: &[(Vec<Vec3>, Vec3)]) -> GeometryResult {
    let mut geometry = GeometryResult {
        geometry: GeometrySection {
            vertices: Vec::new(),
            indices: Vec::new(),
            faces: Vec::new(),
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: Vec::new(),
        face_ids: Vec::new(),
        see_through: Vec::new(),
        sky: Default::default(),
    };
    for (corners, normal) in polygons {
        let tangent = normal.any_orthonormal_vector();
        let base = geometry.geometry.vertices.len() as u32;
        let index_offset = geometry.geometry.indices.len() as u32;
        for corner in corners {
            geometry.geometry.vertices.push(Vertex::new(
                corner.to_array(),
                [0.0, 0.0],
                normal.to_array(),
                tangent.to_array(),
                true,
                [0.0, 0.0],
                0,
            ));
        }
        for k in 1..corners.len() as u32 - 1 {
            geometry
                .geometry
                .indices
                .extend([base, base + k, base + k + 1]);
        }
        geometry.geometry.faces.push(FaceMeta {
            leaf_index: 0,
            texture_index: 0,
        });
        geometry.face_index_ranges.push(FaceIndexRange {
            index_offset,
            index_count: geometry.geometry.indices.len() as u32 - index_offset,
        });
        let mut hasher = blake3::Hasher::new();
        for c in corners.iter().flat_map(|corner| corner.to_array()) {
            hasher.update(&c.to_le_bytes());
        }
        geometry.face_ids.push(StableFaceId {
            geometry: u128::from_le_bytes(hasher.finalize().as_bytes()[..16].try_into().unwrap()),
            variant: 0,
        });
    }
    geometry
}

/// Room A (floor and west wall at the origin) and room B (a floor 40 m
/// east), with `edit` applied.
fn scene(edit: Edit) -> GeometryResult {
    let mut polygons = Vec::new();
    if edit.far_face_ahead {
        polygons.push(floor(100.0, 0.0, 20.0, 20.0, 0.0));
    }
    polygons.extend([
        floor(0.0, 0.0, 6.0, 6.0, 0.0),
        west_wall(0.0),
        floor(40.0, 0.0, 6.0, 6.0, 0.0),
    ]);
    if edit.crate_in_a {
        polygons.extend(crate_faces(
            Vec3::new(4.5, 0.0, 2.5),
            Vec3::new(5.5, 1.0, 3.5),
        ));
    }
    geometry_of(&polygons)
}

fn light(origin: [f64; 3], range: f32, animated: bool) -> MapLight {
    MapLight {
        origin: DVec3::from_array(origin),
        carrier: String::new(),
        light_type: LightType::Point,
        intensity: 1.0,
        color: [1.0, 0.9, 0.8],
        falloff_model: FalloffModel::Linear,
        falloff_range: range,
        light_size: 0.1,
        angular_diameter: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        animation: animated.then(|| LightAnimation {
            period: 1.0,
            phase: 0.0,
            brightness: Some(vec![1.0, 0.5]),
            color: None,
            direction: None,
            start_active: true,
        }),
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: Vec::new(),
        shadow_type: ShadowType::StaticLightMap,
        area: None,
    }
}

/// Animated light A over room A, animated light B over room B, and a static
/// light reaching every face so atlas preparation places every chart.
fn lights() -> Vec<MapLight> {
    vec![
        light([3.0, 2.5, 3.0], 5.0, true),
        light([43.0, 2.5, 3.0], 5.0, true),
        light([60.0, 40.0, 10.0], 200.0, false),
    ]
}

struct Baked {
    section: Vec<u8>,
    report: TexelStepReport,
    entries: Option<WeightMapEntryCounts>,
    /// Each face's stable id and its chart's bake-layer placement.
    placements: Vec<(StableFaceId, [u32; 3])>,
}

fn bake(edit: Edit, cache: Option<&StageCache>) -> Baked {
    let lights = lights();
    let mut geometry = scene(edit);
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let prepared =
        prepare_atlas(&mut geometry, &static_lights, DENSITY, &[]).expect("fixture atlas prepares");
    let (bvh, primitives, bvh_section) = build_bvh(&geometry).expect("fixture BVH builds");
    let (chunks, _) = build_placed_animated_light_chunks(
        &bvh_section,
        &animated_lights,
        &prepared.charts,
        &prepared.placements,
        &geometry.face_index_ranges,
        DENSITY,
        false,
    );
    let (animated, _) = animated_lights.to_parallel_vecs();
    let inputs = WeightMapInputs {
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geometry,
        chunk_section: &chunks,
        lights: &animated,
        face_charts: &prepared.charts,
        face_placements: &prepared.placements,
        layout: &prepared.layout,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        static_atlas_layer_count: prepared.layer_count,
        area_sample_count: 4,
        cut_parents: &prepared.cut_parents,
        penumbra_floor: true,
        step_threshold: TEXEL_STEP_THRESHOLD,
    };
    let control = BakeControl::unrestricted();
    let flags = embedded_emitters(&inputs, &control);
    let bake = bake_animated_light_weight_maps_memoized(&inputs, &flags, cache, &control)
        .expect("the fixture bakes");
    Baked {
        section: bake.section.to_bytes(),
        report: bake.texel_steps,
        entries: bake.entries,
        placements: prepared
            .placements
            .iter()
            .enumerate()
            .map(|(face, placement)| {
                (
                    geometry.face_id(face),
                    [placement.layer, placement.x, placement.y],
                )
            })
            .collect(),
    }
}

/// `warm` equals a cold bake of `edit`: section bytes and step report.
fn assert_equals_cold(warm: &Baked, edit: Edit) {
    let cold = bake(edit, None);
    assert!(warm.section == cold.section, "warm section equals cold");
    assert_eq!(warm.report, cold.report);
}

fn tallies(baked: &Baked) -> Vec<WeightMapEntryTally> {
    baked
        .entries
        .as_ref()
        .expect("a cached bake counts its entries")
        .per_light
        .clone()
}

// L11 (weight maps): a crate on room A's floor, past light A toward +x, lies
// in the reach box of light A's floor entry but not of its west-wall entry,
// which lies between the wall and the light. Light A re-bakes its floor and
// bakes the crate's new faces; its wall entry is served; every light-B entry
// is served. The warm section and step report equal the cold ones.
#[test]
fn a_crate_in_one_lights_reach_rebakes_only_that_lights_entries_that_read_it() {
    let dir = tempfile::tempdir().expect("cache directory");
    let cache = StageCache::new(dir.path()).expect("open stage cache");
    let base = bake(Edit::default(), Some(&cache));
    let [a, b] = tallies(&base)[..] else {
        panic!("two animated lights")
    };
    assert_eq!((a.served, a.baked), (0, 2), "floor and wall");
    assert_eq!((b.served, b.baked), (0, 1), "floor");

    let edit = Edit {
        crate_in_a: true,
        ..Edit::default()
    };
    let warm = bake(edit, Some(&cache));
    let [a, b] = tallies(&warm)[..] else {
        panic!("two animated lights")
    };
    assert_eq!(a.served, 1, "the west wall's entry serves: {a:?}");
    assert!(
        a.baked >= 2,
        "the floor and the crate's lit faces bake: {a:?}"
    );
    assert_eq!((b.served, b.baked), (1, 0), "light B's floor serves");
    assert_equals_cold(&warm, edit);
}

// L2 and placement shift (weight maps): a 20 m floor written ahead of every
// face renumbers every face, and its chart, the largest, packs first and
// moves the rooms' charts in the bake layer. Neither light reaches it: every
// entry serves, and the warm section and step report equal the cold ones.
#[test]
fn a_far_face_ahead_renumbering_and_moving_charts_serves_every_entry() {
    let dir = tempfile::tempdir().expect("cache directory");
    let cache = StageCache::new(dir.path()).expect("open stage cache");
    let base = bake(Edit::default(), Some(&cache));

    let edit = Edit {
        far_face_ahead: true,
        ..Edit::default()
    };
    let warm = bake(edit, Some(&cache));
    let moved = base
        .placements
        .iter()
        .filter(|(id, placement)| {
            warm.placements
                .iter()
                .any(|(other, now)| other == id && now != placement)
        })
        .count();
    assert!(moved > 0, "some room chart moved in the bake layer");
    for tally in tallies(&warm) {
        assert_eq!(tally.baked, 0, "every entry serves: {tally:?}");
        assert!(tally.served > 0);
    }
    assert_equals_cold(&warm, edit);
}
