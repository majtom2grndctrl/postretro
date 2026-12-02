// The direct half at mid poses: a light only a mid pose blocks, and a ramp that squeezes it out.

use super::*;

/// A slab that crosses between the light at (2, 3.5, 2) and the probes
/// under it only half way along its 20 m path: it starts 10 m west and ends
/// 10 m east, out of the light's 4 m reach at both termini. Three poses
/// (`light_poses`), so its middle pose sits right under the light.
fn crossing_slab(ramp: (f32, f32)) -> (MapKinematicMover, PosedMovers, MoverPoses) {
    let mut slab = mover(
        0,
        vec![box_brush(
            DVec3::new(-8.5, 1.5, 1.0),
            DVec3::new(-7.5, 1.6, 3.0),
        )],
        false,
    );
    slab.light_poses = Some(3);
    (slab.light_ramp_start, slab.light_ramp_end) = ramp;
    let waypoints = waypoints(0, DVec3::new(20.0, 0.0, 0.0));
    let mut poses = MoverPoses::resolve(std::slice::from_ref(&slab), &waypoints);
    poses
        .place_poses(
            std::slice::from_ref(&slab),
            1.0,
            &ProbeGridLayout::no_probes(),
        )
        .expect("authored poses place");
    assert_eq!(poses.analysed[0].knots, vec![0.0, 0.5, 1.0]);
    let posed = PosedMovers::resolve(
        &poses,
        std::slice::from_ref(&slab),
        &TextureNamesSection { names: Vec::new() },
    )
    .expect("the slab poses");
    (slab, posed, poses)
}

// A light only a mid pose blocks is gated: its reach misses both termini
// and meets the middle pose, so the channel names it for the mover, and the
// probe under the slab keeps q below 255 at that pose and 255 at both
// termini. The gate's report counts it for the mover as gated only at a mid
// pose. The term record masks it, and the mover's record carries the three
// knots.
#[test]
fn a_light_only_a_mid_pose_blocks_is_gated_at_that_pose_alone() {
    let world = world();
    let light = point_light(DVec3::new(2.0, 3.5, 2.0), 4.0, 0.1);
    let channel = static_light(&light, 0);
    let (slab, posed, poses) = crossing_slab((0.0, 1.0));
    let movers = light_movers(&light, &posed);
    assert_eq!(movers.len(), 1, "a mid pose's reach gates the light");
    assert_eq!(
        movers[0]
            .poses
            .iter()
            .map(Option::is_some)
            .collect::<Vec<_>>(),
        [false, true, false],
        "only the middle pose lies in the light's reach"
    );
    let bake = world.bake(&posed, std::slice::from_ref(&channel));
    assert_eq!(bake.lights.len(), 1, "the light is gated");
    let probe = world.probe_at([2.0, 0.0, 2.0]);
    let entry = bake.lights[0]
        .entries
        .iter()
        .find(|entry| {
            world
                .cells
                .valid_probes(entry.cell as usize)
                .contains(&probe)
        })
        .expect("the probe's cell has an entry");
    let slot = world
        .cells
        .valid_probes(entry.cell as usize)
        .iter()
        .position(|&candidate| candidate == probe)
        .expect("the probe is valid");
    let q = entry.poses_at(slot);
    assert_eq!(q.len(), 3);
    assert!(q[1] < 255, "the middle pose blocks the light: {q:?}");
    assert_eq!([q[0], q[2]], [255, 255], "neither terminus blocks it");
    let reported = super::super::mid_pose_only_lights(&bake, std::slice::from_ref(&channel));
    assert_eq!(
        reported.movers().collect::<Vec<_>>(),
        [(slab.mover_id, &[0usize][..])],
        "the report counts the light for the slab alone"
    );

    let section = channel_section(
        &bake,
        &BounceBlocks::default(),
        &world.cells,
        &MoverRecords::new(std::slice::from_ref(&slab), &poses),
        &super::super::section::MoverPayloadBars::default(),
        |_, _, _| true,
        |_| true,
    )
    .unwrap()
    .expect("the gated light makes a section");
    assert_eq!(section.mover_records[0].knots, vec![0.0, 0.5, 1.0]);
    let decoded = MoverProbeChannelSection::from_bytes(&section.to_bytes()).expect("decodes");
    assert_eq!(decoded, section);
}

// A ramp of (0.6, 0.9) maps the only blocking pose's knot (t 0.5) onto
// t′ 0, so compose never reads it. The bake still bakes it (no pose is
// skipped), and the section id 57 writes from it loads: its record mask is
// the probes some pose gates, and no mover entry stores 255 at every masked
// probe, which the loader would refuse.
#[test]
fn a_ramped_movers_squeezed_out_blocking_pose_still_bakes_and_its_section_loads() {
    let world = world();
    let light = point_light(DVec3::new(2.0, 3.5, 2.0), 4.0, 0.1);
    let channel = static_light(&light, 0);
    let (slab, posed, poses) = crossing_slab((0.6, 0.9));
    let bake = world.bake(&posed, std::slice::from_ref(&channel));
    let gated: Vec<u8> = bake.lights[0]
        .entries
        .iter()
        .flat_map(|entry| (0..entry.visibility.len() / 3).map(move |slot| entry.poses_at(slot)[1]))
        .collect();
    assert!(
        gated.iter().any(|&q| q < 255),
        "the squeezed-out pose still bakes its q"
    );
    let section = channel_section(
        &bake,
        &BounceBlocks::default(),
        &world.cells,
        &MoverRecords::new(std::slice::from_ref(&slab), &poses),
        &super::super::section::MoverPayloadBars::default(),
        |_, _, _| true,
        |_| true,
    )
    .unwrap()
    .expect("a section");
    let record = &section.mover_records[0];
    assert_eq!(
        (record.ramp_start, record.ramp_end, record.knots.clone()),
        (0.6, 0.9, vec![0.0, 0.5, 1.0]),
        "knots are path fractions, not ramped"
    );
    MoverProbeChannelSection::from_bytes(&section.to_bytes()).expect("id 57 loads");
}
