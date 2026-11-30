// The direct half's per-light memo, worker-count determinism and the SH gate's entry bound.

use super::*;

#[test]
fn memo_payloads_round_trip_and_reject_malformed_ones() {
    let cells = two_cells();
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let poses = poses_of(&[slab_mover()]);
    let movers = light_movers(&light, &poses);
    assert_eq!(movers.len(), 1);
    // The grid's first affinity cell sits at world cell (-3, 0, 2).
    let frame = CellFrame::new([-12, 0, 8], cells.affinity_dims);
    let encode = |entries: &[DirectEntry]| encode(entries, &frame);
    let decode = |bytes: &[u8], cells: &ProbeCells, movers: &[LightMover]| {
        decode(bytes, cells, movers, &frame)
    };
    let entries = vec![entry(0, 0), entry(1, 0)];
    let bytes = encode(&entries);
    assert_eq!(&bytes[4..16], &[-3i32, 0, 2].map(i32::to_le_bytes).concat());
    assert_eq!(decode(&bytes, &cells, &movers), Some(entries.clone()));
    assert_eq!(decode(&encode(&[]), &cells, &movers), Some(Vec::new()));
    // The same cells under a grid grown one affinity cell on the low x side
    // decode to their new linear indices.
    let grown = ProbeCells {
        dims: [12, 4, 4],
        affinity_dims: [3, 1, 1],
        valid_masks: vec![0, 1, 1],
    };
    assert_eq!(
        super::decode(
            &bytes,
            &grown,
            &movers,
            &CellFrame::new([-16, 0, 8], [3, 1, 1])
        ),
        Some(
            vec![entry(1, 0), entry(2, 0)]
                .into_iter()
                .map(|e| DirectEntry {
                    tiles: vec![e.cell as u16; DEFAULT_DELTA_PROBE_F16_STRIDE],
                    ..e
                })
                .collect()
        ),
        "a cell keeps its world identity under bounds growth"
    );
    assert!(
        decode(&bytes[..bytes.len() - 1], &cells, &movers).is_none(),
        "short"
    );
    assert!(
        decode(&[bytes.clone(), vec![0]].concat(), &cells, &movers).is_none(),
        "long"
    );
    let swapped = vec![entry(1, 0), entry(0, 0)];
    assert!(
        decode(&encode(&swapped), &cells, &movers).is_none(),
        "out of order"
    );
    assert!(
        decode(&encode(&[entry(0, 5)]), &cells, &movers).is_none(),
        "unknown mover"
    );
    assert!(
        decode(&encode(&[entry(2, 0)]), &cells, &movers).is_none(),
        "past the grid"
    );
    let three_poses = DirectEntry {
        pose_count: 3,
        visibility: vec![7; 3],
        ..entry(0, 0)
    };
    assert!(
        decode(&encode(&[three_poses]), &cells, &movers).is_none(),
        "a pose count unlike the mover's"
    );
    drop(world);
}

// Cache: a warm bake from the memo traces no ray and equals cold; the key
// ignores what never occludes (texture names) and movers the light cannot
// reach, and follows a pose the light reaches.
#[test]
fn the_memo_serves_a_warm_bake_without_tracing_and_keys_on_occlusion_only() {
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let far = point_light(DVec3::new(-3.5, -3.5, -3.5), 1.0, 0.1);
    let lights = [static_light(&light, 0), static_light(&far, 1)];
    let poses = poses_of(&[slab_mover()]);
    let dir = tempfile::tempdir().expect("cache dir");
    let cache = StageCache::new(dir.path()).expect("cache");
    let vertices = world.vertices();
    let scene = world.scene(&vertices);
    let control = BakeControl::unrestricted();

    let cold = world.bake(&poses, &lights);
    let (filled, filling) = counted(2, || {
        bake_direct(&poses, &lights, &scene, Some(&cache), &control).unwrap()
    });
    assert!(filling.shadow_rays > 0);
    let (warm, serving) = counted(2, || {
        bake_direct(&poses, &lights, &scene, Some(&cache), &control).unwrap()
    });
    assert_eq!(serving.shadow_rays, 0, "a memo hit traces nothing");
    for bake in [&filled, &warm] {
        assert_eq!(format!("{:?}", bake.lights), format!("{:?}", cold.lights));
    }

    let key = |scene: &DirectScene<'_>, light: &ChannelLight<'_>, poses: &PosedMovers| {
        memo_key(&cache, light, poses, scene).as_filename()
    };
    let base = key(&scene, &lights[0], &poses);

    let mut retextured = world_with(&world, |geometry| {
        geometry.texture_names.names = vec!["other".into()];
    });
    let retextured_scene = retextured.0.scene(&retextured.1);
    assert_eq!(
        key(&retextured_scene, &lights[0], &poses),
        base,
        "retexture hits"
    );
    retextured.0.geometry.geometry.vertices[0].position[0] = -0.2;
    let moved = world_of(retextured.0.geometry.clone());
    let moved_vertices = moved.vertices();
    let moved_scene = moved.scene(&moved_vertices);
    assert_ne!(
        key(&moved_scene, &lights[0], &poses),
        base,
        "geometry in the light's reach misses"
    );

    // A second mover far from both lights leaves both keys alone; moving the
    // slab's last waypoint re-keys the light reaching it and not the other.
    let far_mover = mover(
        7,
        vec![box_brush(DVec3::splat(30.0), DVec3::splat(31.0))],
        false,
    );
    let with_far = poses_of(&[slab_mover(), far_mover]);
    assert_eq!(key(&scene, &lights[0], &with_far), base);
    let mut moved_waypoints = waypoints(0, DVec3::new(0.0, 3.0, 0.0)).to_vec();
    moved_waypoints.extend(waypoints(7, DVec3::X * 40.0));
    let moved = posed(&[slab_mover()], &moved_waypoints);
    assert_ne!(key(&scene, &lights[0], &moved), base);
    assert_eq!(
        key(&scene, &lights[1], &moved),
        key(&scene, &lights[1], &poses),
        "the far light reaches neither slab pose"
    );
}

/// A copy of `world` with its geometry edited, and that copy's vertices.
fn world_with(world: &World, edit: impl FnOnce(&mut GeometryResult)) -> (World, Vec<[f32; 3]>) {
    let mut geometry = world.geometry.clone();
    edit(&mut geometry);
    let copy = world_of(geometry);
    let vertices = copy.vertices();
    (copy, vertices)
}

// Direct half: the bake does not depend on the worker count.
#[test]
fn the_direct_bake_is_identical_across_worker_counts() {
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let sun = sun();
    let lights = [static_light(&light, 0), static_light(&sun, 1)];
    let poses = poses_of(&[slab_mover()]);
    let (one, _) = counted(1, || world.bake(&poses, &lights));
    let (four, _) = counted(4, || world.bake(&poses, &lights));
    assert!(one.entry_count() > 0);
    assert_eq!(format!("{:?}", one.lights), format!("{:?}", four.lights));
}

/// Bytes a bake's entries hold, by capacity, as the SH gate prices them.
fn held_entry_bytes(bake: &MoverDirectBake) -> u64 {
    bake.lights
        .iter()
        .flat_map(|light| &light.entries)
        .map(|entry| {
            (entry.visibility.capacity() + entry.tiles.capacity() * 2) as u64
                + size_of::<DirectEntry>() as u64
        })
        .sum()
}

// SH gate: the direct half's bound, priced with no ray from
// the bake's own prefilter, covers what the bake holds for a lit point light
// and a sun, and is tighter than charging every cell in the light's reach a
// full cell's payload for every mover it may meet (what it charged before,
// which refused the full hallway at 39.5 GB).
#[test]
fn the_direct_entry_bound_covers_the_bake_within_the_lights_reach() {
    let world = world();
    let poses = poses_of(&[slab_mover()]);
    let full_cell =
        (64 * (2 + DEFAULT_DELTA_PROBE_F16_STRIDE * 2) + size_of::<DirectEntry>()) as u64;
    for light in [
        point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6),
        point_light(DVec3::new(0.0, -3.0, -3.0), 4.6, 0.1),
        sun(),
    ] {
        let bake = world.bake(&poses, &[static_light(&light, 0)]);
        let held = held_entry_bytes(&bake);
        let bound = direct_entry_bound(&[&light], &poses, &world.layout);
        assert!(
            bound >= held,
            "{:?} light: bound {bound} B under the {held} B the bake holds",
            light.light_type
        );
        // Every valid probe in reach, every mover it may meet, a full cell.
        let reached_cells: HashSet<usize> = (0..world.layout.total_probes())
            .filter(|&probe| world.layout.validity[probe] != 0)
            .filter(|&probe| {
                light.light_type == LightType::Directional
                    || world.layout.probe_positions[probe].distance(light.origin)
                        <= f64::from(light.falloff_range) + 1.0
            })
            .map(|probe| {
                let [nx, ny, _] = world.layout.dims.map(|dim| dim as usize);
                let [ax, ay, _] = world.cells.affinity_dims.map(|dim| dim as usize);
                let (x, y, z) = (probe % nx, probe / nx % ny, probe / (nx * ny));
                x / 4 + y / 4 * ax + z / 4 * ax * ay
            })
            .collect();
        let whole_reach =
            light_movers(&light, &poses).len() as u64 * reached_cells.len() as u64 * full_cell;
        assert!(
            bound < whole_reach,
            "{:?} light: bound {bound} B is no tighter than the whole reach's {whole_reach} B",
            light.light_type
        );
    }
}

/// `geometry` with a small far triangle written ahead of every other face,
/// renumbering them, at x −60: far past both lights' reach and past the
/// grid's low x edge (lattice x −52), which it grows.
fn with_far_face_ahead(geometry: &GeometryResult) -> GeometryResult {
    let mut edited = geometry.clone();
    let shift = phase().as_vec3().to_array();
    let template = edited.geometry.vertices[0].clone();
    let far: Vec<Vertex> = [
        [-60.0, -3.0, -3.0],
        [-60.0, -3.0, -2.0],
        [-60.0, -2.0, -3.0],
    ]
    .into_iter()
    .map(|p: [f32; 3]| Vertex {
        position: std::array::from_fn(|a| p[a] + shift[a]),
        ..template.clone()
    })
    .collect();
    let moved = far.len() as u32;
    edited.geometry.vertices.splice(0..0, far);
    for index in &mut edited.geometry.indices {
        *index += moved;
    }
    edited.geometry.indices.splice(0..0, [0, 1, 2]);
    edited
        .geometry
        .faces
        .insert(0, edited.geometry.faces[0].clone());
    for range in &mut edited.face_index_ranges {
        range.index_offset += 3;
    }
    edited.face_index_ranges.insert(
        0,
        FaceIndexRange {
            index_offset: 0,
            index_count: 3,
        },
    );
    // Every face keeps the identity the reach reads: hand-built geometry
    // names faces by content ([`crate::reach_geometry::stable_face_id`]).
    let far_face = crate::reach_geometry::stable_face_id(&edited, 0);
    edited.face_ids = std::iter::once(far_face)
        .chain(
            (0..geometry.face_index_ranges.len())
                .map(|face| crate::reach_geometry::stable_face_id(geometry, face)),
        )
        .collect();
    edited
}

// L2 (mover direct half): a face added ahead of every other, renumbering them
// and growing the grid's low edge, far from every light, keeps every light's
// key; the warm bake reads every light from the memo, traces nothing and
// equals the edited world's cold bake, whose cells moved to new linear
// indices.
#[test]
fn a_far_face_ahead_growing_the_grid_keeps_every_direct_entry() {
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let sideways = point_light(DVec3::new(3.0, -3.0, -3.0), 1.5, 0.1);
    let lights = [static_light(&light, 0), static_light(&sideways, 1)];
    let poses = poses_of(&[slab_mover()]);
    let dir = tempfile::tempdir().expect("cache dir");
    let cache = StageCache::new(dir.path()).expect("cache");
    let control = BakeControl::unrestricted();
    let vertices = world.vertices();
    bake_direct(
        &poses,
        &lights,
        &world.scene(&vertices),
        Some(&cache),
        &control,
    )
    .unwrap();

    let far = world_of(with_far_face_ahead(&world.geometry));
    assert!(
        far.layout.lattice_min[0] < world.layout.lattice_min[0]
            && far.layout.lattice_min[1..] == world.layout.lattice_min[1..],
        "the far face grows only the low x edge: {:?} against {:?}",
        far.layout.lattice_min,
        world.layout.lattice_min
    );
    let far_vertices = far.vertices();
    let far_scene = far.scene(&far_vertices);
    for light in &lights {
        assert_eq!(
            memo_key(&cache, light, &poses, &far_scene).as_filename(),
            memo_key(&cache, light, &poses, &world.scene(&vertices)).as_filename(),
            "a renumbering far from the light keeps its key"
        );
    }
    let cold = far.bake(&poses, &lights);
    assert!(cold.entry_count() > 0);
    let (warm, counts) = counted(2, || {
        bake_direct(&poses, &lights, &far_scene, Some(&cache), &control).unwrap()
    });
    assert_eq!(counts.shadow_rays, 0, "every light hits its memo");
    assert!(
        warm.memo.hits > 0 && warm.memo.misses == 0,
        "every gated light hits: {:?}",
        warm.memo
    );
    assert_eq!(format!("{:?}", warm.lights), format!("{:?}", cold.lights));
}

// L9 (mover direct half): two lights, each gating its own mover, in different
// places. A brush edit inside one light's reach re-keys that light alone; the
// other's entry hits, and the warm bake equals the edited world's cold bake.
#[test]
fn an_edit_in_one_lights_reach_rebakes_only_that_lights_direct_entry() {
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let other = point_light(DVec3::new(3.0, -3.0, -3.0), 1.5, 0.1);
    let lights = [static_light(&light, 0), static_light(&other, 1)];
    // A second mover beside the other light, parked 40 m east at its last
    // waypoint.
    let beside = mover(
        1,
        vec![box_brush(
            DVec3::new(2.5, -3.7, -3.5),
            DVec3::new(3.5, -3.6, -2.5),
        )],
        false,
    );
    let poses = poses_of(&[slab_mover(), beside]);
    let dir = tempfile::tempdir().expect("cache dir");
    let cache = StageCache::new(dir.path()).expect("cache");
    let control = BakeControl::unrestricted();
    let vertices = world.vertices();
    let scene = world.scene(&vertices);
    let filled = bake_direct(&poses, &lights, &scene, Some(&cache), &control).unwrap();
    assert!(
        filled
            .lights
            .iter()
            .any(|entries| entries.entries.iter().any(|entry| entry.mover_id == 1)),
        "the other light gates its own mover"
    );

    // The occluding triangle's −z corner moves: inside the slab light's
    // reach, outside the other's.
    let (edited, edited_vertices) = world_with(&world, |geometry| {
        geometry.geometry.vertices[0].position[0] -= 0.1;
    });
    let edited_scene = edited.scene(&edited_vertices);
    assert_ne!(
        memo_key(&cache, &lights[0], &poses, &edited_scene).as_filename(),
        memo_key(&cache, &lights[0], &poses, &scene).as_filename(),
        "the edit lies in the slab light's reach"
    );
    assert_eq!(
        memo_key(&cache, &lights[1], &poses, &edited_scene).as_filename(),
        memo_key(&cache, &lights[1], &poses, &scene).as_filename(),
        "the edit lies outside the other light's reach"
    );
    let cold = edited.bake(&poses, &lights);
    let warm = bake_direct(&poses, &lights, &edited_scene, Some(&cache), &control).unwrap();
    assert_eq!(
        (warm.memo.hits, warm.memo.misses),
        (1, 1),
        "the slab light re-bakes, the other hits"
    );
    assert_eq!(format!("{:?}", warm.lights), format!("{:?}", cold.lights));
}
