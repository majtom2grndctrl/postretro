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
    let entries = vec![entry(0, 0), entry(1, 0)];
    let bytes = encode(&entries);
    assert_eq!(decode(&bytes, &cells, &movers), Some(entries.clone()));
    assert_eq!(decode(&encode(&[]), &cells, &movers), Some(Vec::new()));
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

    let memo = DirectMemo::new(&cache, MemoPrefix::new(&scene));
    let key = |memo: &DirectMemo<'_>, light: &ChannelLight<'_>, poses: &PosedMovers| {
        memo.key(light, &light_movers(&light.baked, poses))
            .as_filename()
    };
    let base = key(&memo, &lights[0], &poses);

    let mut retextured = world_with(&world, |geometry| {
        geometry.texture_names.names = vec!["other".into()];
    });
    let retextured_scene = retextured.0.scene(&retextured.1);
    let retextured_memo = DirectMemo::new(&cache, MemoPrefix::new(&retextured_scene));
    assert_eq!(
        key(&retextured_memo, &lights[0], &poses),
        base,
        "retexture hits"
    );
    retextured.0.geometry.geometry.vertices[0].position[0] = -0.2;
    let moved_scene = retextured.0.scene(&retextured.1);
    let moved_memo = DirectMemo::new(&cache, MemoPrefix::new(&moved_scene));
    assert_ne!(
        key(&moved_memo, &lights[0], &poses),
        base,
        "geometry misses"
    );

    // A second mover far from both lights leaves both keys alone; moving the
    // slab's last waypoint re-keys the light reaching it and not the other.
    let far_mover = mover(
        7,
        vec![box_brush(DVec3::splat(30.0), DVec3::splat(31.0))],
        false,
    );
    let with_far = poses_of(&[slab_mover(), far_mover]);
    assert_eq!(key(&memo, &lights[0], &with_far), base);
    let mut moved_waypoints = waypoints(0, DVec3::new(0.0, 3.0, 0.0)).to_vec();
    moved_waypoints.extend(waypoints(7, DVec3::X * 40.0));
    let moved = posed(&[slab_mover()], &moved_waypoints);
    assert_ne!(key(&memo, &lights[0], &moved), base);
    assert_eq!(
        key(&memo, &lights[1], &moved),
        key(&memo, &lights[1], &poses),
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
