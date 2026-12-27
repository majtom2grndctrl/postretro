// The direct half's production q: the joint sample set, the enclosing-terminus
// and enclosing mid-pose rules, suns and spinners, and animated and area lights' own tiles.

use super::*;
use crate::ray_traversal::AtSky;

// Every stored q is the posed clear count over the joint
// sample set's static clear count, same seed, and its byte scales the
// light's term in the posed direct bake.
#[test]
fn production_q_is_the_joint_sample_surviving_fraction_at_every_gated_probe() {
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let channel = static_light(&light, 4);
    let movers = [slab_mover()];
    let poses = poses_of(&movers);
    let bake = world.bake(&poses, std::slice::from_ref(&channel));
    assert_eq!(bake.lights.len(), 1, "the light under the slab is gated");
    let gated = &bake.lights[0];
    assert_eq!(gated.light_index, 4);

    let first = PosedOccluder::new(Arc::clone(
        &poses.movers()[0].solids[Terminus::First.index()],
    ));
    let ctx = world.ctx();
    let (mut checked, mut partial, mut enclosed) = (0, 0, 0);
    for entry in &gated.entries {
        for (slot, probe) in world
            .cells
            .valid_probes(entry.cell as usize)
            .into_iter()
            .enumerate()
        {
            let point = vec3_from(world.layout.probe_positions[probe]);
            let stored = entry.visibility[2 * slot];
            let Some((radiance, l)) = incident_radiance_at_point(&light, point) else {
                assert_eq!(stored, 255);
                continue;
            };
            if radiance == Vec3::ZERO {
                assert_eq!(stored, 255);
                continue;
            }
            if first.encloses(point) {
                // The enclosing terminus reads the mover-absent term.
                assert_eq!(stored, 255, "probe {probe} is enclosed");
                enclosed += 1;
                continue;
            }
            let joint = joint_soft_visibility(
                point,
                l,
                &light,
                soft_visibility_seed(world.layout.probe_seed(probe), 0, channel.seed_axis),
                DEFAULT_AREA_SAMPLE_COUNT,
                ProbeEarlyOut::Agreed,
                |from, to| segment_clear(&ctx, from, to, AtSky::Blocked),
                |from, to| first.blocks(ctx.geometry, from, to, AtSky::Blocked),
            );
            let expected = if joint.meets_mover() {
                joint.surviving_byte()
            } else {
                255
            };
            assert_eq!(stored, expected, "probe {probe}");
            assert_eq!(
                entry.visibility[2 * slot + 1],
                255,
                "the last pose is 100 m up"
            );
            checked += 1;
            if joint.meets_mover() && joint.posed_clear > 0 {
                partial += 1;
                // The posed direct bake scales the term by the same byte.
                let bake_term = |posed: Option<&PosedOccluder>| {
                    bake_probe_direct_rgb_posed(
                        &ctx,
                        point,
                        &[&light],
                        &[channel.seed_axis],
                        &[ProbeEarlyOut::Agreed],
                        world.layout.probe_seed(probe),
                        posed,
                    )[0]
                };
                let q = bake_term(Some(&first)) / bake_term(None);
                assert!(
                    (q - f32::from(stored) / 255.0).abs() <= 1.0 / 510.0 + 1.0e-5,
                    "probe {probe}: baked q {q} against stored {stored}"
                );
            }
        }
    }
    assert!(
        checked > 0 && partial > 0 && enclosed == 1,
        "{checked} probes, {partial} in penumbra, {enclosed} enclosed"
    );
}

// A light the mover is a candidate for, whose samples never
// meet it, stores no entry.
#[test]
fn a_light_whose_samples_never_meet_the_pose_stores_no_entry() {
    let world = world();
    let light = point_light(DVec3::new(0.0, -3.0, -3.0), 4.6, 0.1);
    let poses = poses_of(&[slab_mover()]);
    assert!(
        !light_movers(&light, &poses).is_empty(),
        "the light's reach touches the slab's bounds"
    );
    let bake = world.bake(&poses, &[static_light(&light, 0)]);
    assert!(bake.lights.is_empty(), "{:?}", bake.lights);
}

// Enclosing terminus: a valid probe inside a posed
// brush stores q = 255 for that pose and reads the light's mover-absent
// term, though every segment from it starts in solid. With q = 255 at both
// termini it leaves the record's probe mask, which stays tight: exactly the
// probes some mover gates.
#[test]
fn an_enclosed_probe_stores_q_255_and_leaves_the_tight_mask() {
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let movers = [slab_mover()];
    let poses = poses_of(&movers);
    let bake = world.bake(&poses, &[static_light(&light, 0)]);
    let inside = world.probe_at([2.0, 0.0, 2.0]);
    let point = vec3_from(world.layout.probe_positions[inside]);
    let first = PosedOccluder::new(Arc::clone(
        &poses.movers()[0].solids[Terminus::First.index()],
    ));
    assert!(first.encloses(point), "the block encloses the probe");
    assert!(
        first.blocks(
            &world.geometry,
            point,
            light.origin.as_vec3(),
            AtSky::Blocked
        ),
        "the per-ray rule still blocks its segments"
    );
    let ([q0, q1], _) =
        probe_payload(&world, &bake.lights[0], 0, inside).expect("the slab gates the probe's cell");
    assert_eq!(
        (q0, q1),
        (255, 255),
        "both termini read the mover-absent term"
    );

    let section = channel_section(
        &bake,
        &BounceBlocks::default(),
        &world.cells,
        &MoverRecords::new(&movers, &MoverPoses::default()),
        &super::super::section::MoverPayloadBars::default(),
        |_, _, _| false,
        |_| true,
    )
    .unwrap()
    .expect("the slab gates the light");
    let mut masked = 0;
    for view in section.direct_record_views() {
        for probe in world.cells.valid_probes(view.cell as usize) {
            let (pair, _) = probe_payload(&world, &bake.lights[0], 0, probe)
                .expect("the entry covers every valid probe of its cell");
            let gated = pair.iter().any(|&q| q < 255);
            assert_eq!(
                masked_slot(&world, &view, probe).is_some(),
                gated,
                "probe {probe}: masked exactly where q < 255"
            );
            masked += usize::from(gated);
        }
    }
    assert!(masked > 0, "the slab gates some probe");
    assert!(
        section
            .direct_record_views()
            .all(|view| masked_slot(&world, &view, inside).is_none()),
        "the enclosed probe stores nothing"
    );
    assert_eq!(
        MoverProbeChannelSection::from_bytes(&section.to_bytes()).expect("decodes"),
        section
    );
}

// Direct half, enclosed mid poses and edge copy: a mid pose inside a run of
// poses that enclose a probe runs the same joint trace as every other pose
// and stores the q it leaves, 0 here where the light is statically clear: a
// traced value, never a flag, and nothing is marked across (epoch 7 has no
// across block). The run's first and last poses compose reads store their
// read clear neighbour's q instead: under the helper's ramp (0.25, 0.75)
// compose reads poses 0, 3, 4, 5 and 8, so the run's entry, pose 3, takes
// terminus 0's q and its exit, pose 5, terminus 8's. The termini keep their
// own: here the box shadows the probe at the first pose and has sunk below
// it at the last. And the termini's q is the bake's at `light_poses 2`
// exactly, so the dark mid poses leave rest bytes untouched.
#[test]
fn a_probe_a_mid_pose_encloses_stores_its_traced_q_and_the_termini_are_unchanged() {
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let sinker = |light_poses| {
        let mut sinker = mover(
            0,
            vec![box_brush(
                DVec3::new(1.0, 0.5, 1.0),
                DVec3::new(3.0, 1.5, 3.0),
            )],
            false,
        );
        sinker.light_poses = Some(light_poses);
        sinker.nodes = path(0, DVec3::new(0.0, -2.0, 0.0));
        let movers = [sinker];
        let mut mover_poses = MoverPoses::resolve(&movers);
        mover_poses
            .place_poses(&movers, 1.0, &ProbeGridLayout::no_probes())
            .expect("authored poses place");
        let poses = PosedMovers::resolve(
            &mover_poses,
            &movers,
            &TextureNamesSection { names: Vec::new() },
        )
        .expect("the sinker poses");
        (movers, mover_poses, poses)
    };
    let (movers, mover_poses, poses) = sinker(9);
    let solids = &poses.movers()[0].solids;
    assert_eq!(solids.len(), 9, "light_poses 9");
    let inside = world.probe_at([2.0, 0.0, 2.0]);
    let point = vec3_from(world.layout.probe_positions[inside]);
    assert_eq!(
        solids
            .iter()
            .map(|solid| solid.encloses(point))
            .collect::<Vec<_>>(),
        [false, false, false, true, true, true, false, false, false],
        "poses 3 to 5 enclose the probe"
    );
    let mid = PosedOccluder::new(Arc::clone(&solids[4]));
    assert!(
        mid.blocks(
            &world.geometry,
            point,
            light.origin.as_vec3(),
            AtSky::Blocked
        ),
        "the per-ray rule blocks the enclosed probe's segments"
    );

    let bake = world.bake(&poses, &[static_light(&light, 0)]);
    let q_of = |bake: &MoverDirectBake, probe: usize| -> Option<Vec<u8>> {
        bake.lights[0].entries.iter().find_map(|entry| {
            world
                .cells
                .valid_probes(entry.cell as usize)
                .iter()
                .position(|&at| at == probe)
                .map(|slot| entry.poses_at(slot).to_vec())
        })
    };
    let q = q_of(&bake, inside).expect("the sinker gates the probe's cell");
    assert!(
        q[0] < 255,
        "the box shadows the probe at the first pose: {q:?}"
    );
    assert_eq!(q[4], 0, "inside the run: traced, every sample blocked");
    let records = MoverRecords::new(&movers, &mover_poses);
    let read: Vec<u32> = records
        .get(0)
        .expect("the sinker's record")
        .effective_knots()
        .iter()
        .map(|knot| knot.pose)
        .collect();
    assert_eq!(
        read,
        [0, 3, 4, 5, 8],
        "the ramp squeezes out poses 1, 2, 6 and 7"
    );
    assert_eq!(
        q[3], q[0],
        "the run's entry copies the read clear pose before it"
    );
    assert_eq!(
        q[5], q[8],
        "the run's exit copies the read clear pose after it"
    );
    assert_eq!(q[8], 255, "sunk below the probe at the last pose");

    // Rest: every probe's terminus q equals the two-pose bake's.
    let (_, _, termini_only) = sinker(2);
    let two = world.bake(&termini_only, &[static_light(&light, 0)]);
    let mut compared = 0;
    for probe in (0..world.layout.probe_positions.len()).filter(|&p| world.layout.validity[p] != 0)
    {
        let nine = q_of(&bake, probe).map(|q| [q[0], q[8]]);
        let two = q_of(&two, probe).map(|q| [q[0], q[1]]);
        assert_eq!(
            nine.unwrap_or([255; 2]),
            two.unwrap_or([255; 2]),
            "probe {probe}: terminus q unchanged by the mid pose"
        );
        compared += usize::from(nine.is_some());
    }
    assert!(compared > 0);

    let section = channel_section(
        &bake,
        &BounceBlocks::default(),
        &world.cells,
        &records,
        &super::super::section::MoverPayloadBars::default(),
        |_, _, _| false,
        |_| true,
    )
    .unwrap()
    .expect("the sinker gates the light");
    assert_eq!(
        MoverProbeChannelSection::from_bytes(&section.to_bytes()).expect("decodes"),
        section
    );
    let view = section
        .direct_record_views()
        .find(|view| masked_slot(&world, view, inside).is_some())
        .expect("the enclosed probe is masked");
    let slot = masked_slot(&world, &view, inside).unwrap();
    assert_eq!(
        view.movers().next().unwrap().probe_q(slot),
        &q[..],
        "the section stores the traced q at every pose"
    );
}

// A probe a hair off a posed face, outside it, is not enclosed: its q is
// still the joint ratio, the samples that cross into the brush blocked and
// the rest clear. (The lift rule itself, one verdict per ray in every posed
// trace, is `a_probe_a_hair_off_a_posed_face_reads_one_inside_verdict_…`.)
#[test]
fn a_probe_beside_a_face_is_not_enclosed_and_keeps_the_per_ray_rule() {
    let world = world();
    // The light straight above the probe at (2, 0, 1); the block's −z
    // face sits 0.05 mm past the probe, so the probe is outside it.
    let light = point_light(DVec3::new(2.0, 3.5, 1.0), 10.0, 0.6);
    let beside = mover(
        0,
        vec![box_brush(
            DVec3::new(1.5, -0.5, 1.000_05),
            DVec3::new(2.5, 0.5, 2.0),
        )],
        false,
    );
    let poses = poses_of(&[beside]);
    let probe = world.probe_at([2.0, 0.0, 1.0]);
    let point = vec3_from(world.layout.probe_positions[probe]);
    let first = PosedOccluder::new(Arc::clone(
        &poses.movers()[0].solids[Terminus::First.index()],
    ));
    assert!(!first.encloses(point), "the probe is beside the face");
    let ctx = world.ctx();
    let (_, l) = incident_radiance_at_point(&light, point).expect("lit");
    let joint = joint_soft_visibility(
        point,
        l,
        &light,
        soft_visibility_seed(world.layout.probe_seed(probe), 0, 3),
        DEFAULT_AREA_SAMPLE_COUNT,
        ProbeEarlyOut::Agreed,
        |from, to| segment_clear(&ctx, from, to, AtSky::Blocked),
        |from, to| first.blocks(ctx.geometry, from, to, AtSky::Blocked),
    );
    assert!(
        joint.meets_mover() && joint.posed_clear > 0,
        "some samples' lifts cross the face, some do not: {joint:?}"
    );
    let bake = world.bake(&poses, &[static_light(&light, 0)]);
    let ([q0, q1], _) = probe_payload(&world, &bake.lights[0], 0, probe).expect("gated");
    assert_eq!((q0, q1), (joint.surviving_byte(), 255));
    assert!(q0 < 255);
}

// Enclosure takes the gather's lift as an inset: a probe 0.5 mm inside a
// posed face is not enclosed, so it traces the joint set and stores its
// per-ray q; one 2 mm inside is enclosed and stores q = 255, though every
// segment from it is blocked as well. The light sits beyond the box, so
// every segment crosses it either way.
#[test]
fn a_probe_within_the_lift_of_a_face_stores_its_per_ray_q_and_one_past_it_stores_255() {
    let world = world();
    let light = point_light(DVec3::new(2.0, 0.0, 4.5), 10.0, 0.6);
    let probe = world.probe_at([2.0, 0.0, 1.0]);
    let point = vec3_from(world.layout.probe_positions[probe]);
    let ctx = world.ctx();
    let (_, l) = incident_radiance_at_point(&light, point).expect("lit");
    for (depth_m, enclosed) in [(5.0e-4, false), (2.0e-3, true)] {
        // The box's −z face sits `depth_m` short of the probe.
        let block = mover(
            0,
            vec![box_brush(
                DVec3::new(1.5, -0.5, 1.0 - depth_m),
                DVec3::new(2.5, 0.5, 1.5),
            )],
            false,
        );
        let poses = poses_of(&[block]);
        let first = PosedOccluder::new(Arc::clone(
            &poses.movers()[0].solids[Terminus::First.index()],
        ));
        assert_eq!(first.encloses(point), enclosed, "{depth_m} m inside");
        let joint = joint_soft_visibility(
            point,
            l,
            &light,
            soft_visibility_seed(world.layout.probe_seed(probe), 0, 3),
            DEFAULT_AREA_SAMPLE_COUNT,
            ProbeEarlyOut::Agreed,
            |from, to| segment_clear(&ctx, from, to, AtSky::Blocked),
            |from, to| first.blocks(ctx.geometry, from, to, AtSky::Blocked),
        );
        assert!(
            joint.meets_mover() && joint.surviving_byte() < 255,
            "{depth_m} m: the box blocks the light's samples: {joint:?}"
        );
        let bake = world.bake(&poses, &[static_light(&light, 0)]);
        let ([q0, q1], _) = probe_payload(&world, &bake.lights[0], 0, probe).expect("gated");
        let expected = if enclosed {
            255
        } else {
            joint.surviving_byte()
        };
        assert_eq!((q0, q1), (expected, 255), "{depth_m} m");
    }
}

// A sun the posed brushes block stores q < 1, and a spinner,
// which has no parked pose, stores no entry.
#[test]
fn a_blocked_sun_stores_q_below_one_and_a_spinner_stores_no_entry() {
    let world = world();
    let sun = sun();
    let poses = poses_of(&[slab_mover()]);
    let bake = world.bake(&poses, &[static_light(&sun, 0)]);
    let under = world.probe_at([1.0, 0.0, 1.0]);
    let ([first, _], _) = probe_payload(&world, &bake.lights[0], 0, under).expect("gated");
    assert!(first < 255, "the slab hides the sun: q₀ byte {first}");

    let spinner = mover(
        3,
        vec![box_brush(
            DVec3::new(-5.0, 1.5, -5.0),
            DVec3::new(5.0, 1.6, 5.0),
        )],
        true,
    );
    let poses = poses_of(&[spinner]);
    assert!(poses.is_empty());
    let bake = world.bake(&poses, &[static_light(&sun, 0)]);
    assert!(bake.lights.is_empty());
}

// The carried tile is the light's own term as id 45 bakes it: unit radiance,
// its content seed axis, at the same probe.
#[test]
fn an_animated_lights_own_tile_equals_its_id_45_tile() {
    let world = world();
    let mut authored = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    authored.animation = Some(crate::map_data::LightAnimation {
        period: 1.0,
        phase: 0.0,
        brightness: Some(vec![0.0, 1.0]),
        color: None,
        direction: None,
        start_active: true,
    });
    authored.intensity = 3.0;
    let lights = [authored.clone()];
    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&lights);
    let animated_lights = crate::light_namespaces::AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &world.bvh,
        primitives: &world.primitives,
        geometry: &world.geometry,
        tree: &world.tree,
        exterior_leaves: &world.exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: 1,
    };
    let mutable =
        crate::delta_drop_policy::ScriptMutableDescriptorSlots::empty(animated_lights.len());
    let id45 = crate::animated_direct_sh_bake::bake_animated_direct_sh_delta_volumes(
        &crate::animated_direct_sh_bake::AnimatedDirectShBakeInputs {
            sh_ctx: &sh_ctx,
            portals: &[],
            animated_lights: &animated_lights,
            mutable_descriptors: &mutable,
            embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
        },
        &ShConfig { probe_spacing: 1.0 },
    )
    .expect("id 45");

    let mut baked = authored.clone();
    baked.intensity = 1.0;
    baked.color = [1.0; 3];
    let channel = ChannelLight {
        namespace: MoverLightNamespace::AnimatedBaked,
        light_index: 0,
        baked,
        authored: &authored,
        source_index: 0,
        seed_axis: light_seed_axis(&authored),
        early_out: ProbeEarlyOut::Agreed,
        policy: AffinityReachPolicy::DIRECT,
    };
    let bake = world.bake(&poses_of(&[slab_mover()]), &[channel]);
    let probe = world.probe_at([1.0, 0.0, 1.0]);
    let (_, tile) = probe_payload(&world, &bake.lights[0], 0, probe).expect("gated");

    // Id 45's dense sub-block for the probe's cell, at the probe's local slot.
    let cell = world
        .cells
        .valid_masks
        .iter()
        .enumerate()
        .find(|(cell, _)| world.cells.valid_probes(*cell).contains(&probe))
        .map(|(cell, _)| cell)
        .unwrap();
    let entry = id45.affinity_offsets[cell] as usize;
    assert_eq!(id45.affinity_lights[entry], 0);
    let local = world
        .cells
        .valid_probes(cell)
        .iter()
        .position(|&candidate| candidate == probe)
        .unwrap();
    // Every probe of this grid is valid, so the dense local is the slot.
    let start = (entry * 64 + local) * DEFAULT_DELTA_PROBE_F16_STRIDE;
    assert_eq!(
        tile,
        &id45.delta_subblocks[start..start + DEFAULT_DELTA_PROBE_F16_STRIDE]
    );
}

// AC 11 (mover channel, production bake): a 2 × 2 m panel above the slab.
// Each stored q is the surviving byte of the area light's joint visibility
// over its polygons' solid-angle samples, lifted along Φ̂; the posed direct
// bake scales the light's polygon projection by that byte; and each stored
// tile is the packed polygon projection, never a single-direction one.
#[test]
fn an_area_lights_q_and_tile_integrate_over_its_polygons() {
    use crate::area_light::test_lights::{area_light, ceiling_panel};
    use crate::sh_bake::pack_octahedral_irradiance_tile;
    use postretro_level_format::octahedral::{
        DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
    };

    let world = world();
    let light = area_light(
        vec![ceiling_panel([-1.0, 1.0], [-1.0, 1.0], 3.5)],
        1.0,
        Some(10.0),
    );
    let channel = static_light(&light, 2);
    let poses = poses_of(&[slab_mover()]);
    let bake = world.bake(&poses, std::slice::from_ref(&channel));
    assert_eq!(bake.lights.len(), 1, "the panel over the slab is gated");
    let first = PosedOccluder::new(Arc::clone(
        &poses.movers()[0].solids[Terminus::First.index()],
    ));
    let ctx = world.ctx();
    let (mut checked, mut partial) = (0, 0);
    for entry in &bake.lights[0].entries {
        for (slot, probe) in world
            .cells
            .valid_probes(entry.cell as usize)
            .into_iter()
            .enumerate()
        {
            let point = vec3_from(world.layout.probe_positions[probe]);
            let term = |posed: Option<&PosedOccluder>| {
                bake_probe_direct_rgb_posed(
                    &ctx,
                    point,
                    &[&light],
                    &[channel.seed_axis],
                    &[ProbeEarlyOut::Agreed],
                    world.layout.probe_seed(probe),
                    posed,
                )
            };
            let packed: Vec<u16> = pack_octahedral_irradiance_tile(
                &term(None),
                true,
                DEFAULT_IRRADIANCE_TILE_DIMENSION,
                DEFAULT_IRRADIANCE_TILE_BORDER,
            )
            .into_iter()
            .flat_map(|texel| [texel.rgba[0], texel.rgba[1], texel.rgba[2]])
            .collect();
            assert_eq!(
                &entry.tiles[slot * DEFAULT_DELTA_PROBE_F16_STRIDE
                    ..(slot + 1) * DEFAULT_DELTA_PROBE_F16_STRIDE],
                &packed[..],
                "probe {probe}: the tile is the polygon projection's"
            );
            let stored = entry.visibility[2 * slot];
            let Some((_, l)) = incident_radiance_at_point(&light, point) else {
                assert_eq!(stored, 255);
                continue;
            };
            if first.encloses(point) {
                assert_eq!(stored, 255, "probe {probe} is enclosed");
                continue;
            }
            let joint = joint_soft_visibility(
                point,
                l,
                &light,
                soft_visibility_seed(world.layout.probe_seed(probe), 0, channel.seed_axis),
                DEFAULT_AREA_SAMPLE_COUNT,
                ProbeEarlyOut::Agreed,
                |from, to| segment_clear(&ctx, from, to, AtSky::Blocked),
                |from, to| first.blocks(ctx.geometry, from, to, AtSky::Blocked),
            );
            let expected = if joint.meets_mover() {
                joint.surviving_byte()
            } else {
                255
            };
            assert_eq!(stored, expected, "probe {probe}");
            checked += 1;
            if joint.meets_mover() && joint.posed_clear > 0 {
                partial += 1;
                let q = term(Some(&first))[0] / term(None)[0];
                assert!(
                    (q - f32::from(stored) / 255.0).abs() <= 1.0 / 510.0 + 1.0e-5,
                    "probe {probe}: baked q {q} against stored {stored}"
                );
            }
        }
    }
    assert!(
        checked > 0 && partial > 0,
        "{checked} probes, {partial} in penumbra"
    );
}
