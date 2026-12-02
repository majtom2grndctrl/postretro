// The direct half's term records and the own-tile flag against ids 41 and 45 as emitted.

use super::*;

/// The slab mover and a second mover holding the same brushes at its first
/// waypoint, so both gate the light under the slab at the same probes.
fn twin_slab_movers() -> [MapKinematicMover; 2] {
    let slab = slab_mover();
    let twin = mover(1, slab.brush_volumes.clone(), false);
    [slab, twin]
}

// Term records: two movers gating one light at one cell share one record,
// which stores the light's tile once, at its masked probes, and each mover's
// q pairs under it.
#[test]
fn two_movers_gating_one_light_at_one_cell_store_its_tile_once() {
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let movers = twin_slab_movers();
    let bake = world.bake(&poses_of(&movers), &[static_light(&light, 4)]);
    let gated = &bake.lights[0];
    let section = channel_section(
        &bake,
        &BounceBlocks::default(),
        &world.cells,
        &MoverRecords::new(&movers, &MoverPoses::default()),
        &super::super::section::MoverPayloadBars::default(),
        |_, _, _| true,
        |_| true,
    )
    .unwrap()
    .expect("the slabs gate the light");

    let shared: Vec<_> = section
        .direct_record_views()
        .filter(|view| view.mover_ids == [0, 1])
        .collect();
    assert!(!shared.is_empty(), "both movers gate the light at one cell");
    for view in &shared {
        let masked = view.record.masked_probe_count();
        assert_eq!(
            view.own_tiles.map(|tiles| tiles.len()),
            Some(masked * DEFAULT_DELTA_PROBE_F16_STRIDE),
            "one tile per masked probe, not one per mover"
        );
        for probe in world.cells.valid_probes(view.cell as usize) {
            let Some(slot) = masked_slot(&world, view, probe) else {
                continue;
            };
            for mover in view.movers() {
                let (pair, tile) = probe_payload(&world, gated, mover.mover_id, probe)
                    .expect("each mover's entry covers the probe");
                assert_eq!(
                    mover.probe_q(slot),
                    pair,
                    "mover {} probe {probe}",
                    mover.mover_id
                );
                assert_eq!(
                    view.own_tile(slot).map(|tile| tile.to_vec()),
                    Some(tile.to_vec()),
                    "probe {probe}"
                );
            }
        }
    }
    let counts = section.direct_counts();
    assert_eq!(
        section.own_tiles.len(),
        counts.own_tile_probes * DEFAULT_DELTA_PROBE_F16_STRIDE
    );
    assert!(
        counts.mover_entries > counts.records,
        "some record holds two movers: {counts:?}"
    );
    assert_eq!(
        MoverProbeChannelSection::from_bytes(&section.to_bytes()).expect("decodes"),
        section
    );
}

// Term records: a valid probe where every mover keeps q = 255 at both
// termini is left out of the record's mask, so it stores neither q nor a
// tile; every masked probe has some mover below 255.
#[test]
fn the_mask_leaves_out_a_probe_every_mover_leaves_at_255() {
    let world = world();
    let light = point_light(DVec3::new(0.0, 3.5, 0.0), 10.0, 0.6);
    let movers = twin_slab_movers();
    let bake = world.bake(&poses_of(&movers), &[static_light(&light, 4)]);
    let gated = &bake.lights[0];
    let section = channel_section(
        &bake,
        &BounceBlocks::default(),
        &world.cells,
        &MoverRecords::new(&movers, &MoverPoses::default()),
        &super::super::section::MoverPayloadBars::default(),
        |_, _, _| true,
        |_| true,
    )
    .unwrap()
    .expect("the slabs gate the light");

    let mut excluded = 0;
    for view in section.direct_record_views() {
        for probe in world.cells.valid_probes(view.cell as usize) {
            let changed = view.mover_ids.iter().any(|&mover_id| {
                probe_payload(&world, gated, mover_id, probe)
                    .is_some_and(|(pair, _)| pair.iter().any(|&q| q < 255))
            });
            let slot = masked_slot(&world, &view, probe);
            assert_eq!(slot.is_some(), changed, "probe {probe}");
            if let Some(slot) = slot {
                assert!(view.movers().any(|mover| mover.probe_q(slot) != [255, 255]));
            } else {
                excluded += 1;
            }
        }
    }
    assert!(
        excluded > 0,
        "some valid probe of a gated cell is unchanged"
    );
}

fn id41(levels: Vec<u8>, offsets: Vec<u32>, lights: Vec<u32>) -> DirectShDeltaVolumesSection {
    DirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [2, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        valid_probe_masks: vec![u64::MAX; 2],
        cell_levels: levels,
        affinity_offsets: offsets,
        affinity_lights: lights,
        delta_subblocks: Vec::new(),
    }
}

// Own-tile flag: an entry carries its light's tile unless ids 41 or 45, as
// emitted, hold the term per probe at its cell: a static light with no id-41
// entry there, or whose cell id 41 stores coarser, carries it.
#[test]
fn the_own_tile_flag_follows_ids_41_and_45_as_emitted() {
    let selection = EntityShadowLightsSection {
        light_indices: vec![2, 9],
    };
    // Slot 1 (AlphaLights 9) has entries at both cells; cell 1 is coarsened.
    let direct = id41(vec![0, 1], vec![0, 1, 2], vec![1, 1]);
    let animated = AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [2, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0, 1],
        valid_probe_masks: vec![u64::MAX; 2],
        cell_levels: vec![0, 0],
        affinity_offsets: vec![0, 0, 1],
        affinity_lights: vec![1],
        delta_subblocks: Vec::new(),
    };
    let emitted = EmittedDirectEntries {
        selection: Some(&selection),
        direct: Some(&direct),
        animated: Some(&animated),
    };
    use MoverLightNamespace::{AnimatedBaked, StaticLight};
    assert!(emitted.holds_per_probe(0, StaticLight, 9));
    assert!(!emitted.holds_per_probe(1, StaticLight, 9), "coarsened");
    assert!(
        !emitted.holds_per_probe(0, StaticLight, 2),
        "no entry at the cell"
    );
    assert!(!emitted.holds_per_probe(0, StaticLight, 5), "not selected");
    assert!(emitted.holds_per_probe(1, AnimatedBaked, 1));
    assert!(!emitted.holds_per_probe(0, AnimatedBaked, 1));
    let other_light = AnimatedDirectShDeltaVolumesSection {
        affinity_lights: vec![0],
        ..animated.clone()
    };
    assert!(!emitted_with(&selection, &direct, &other_light).holds_per_probe(1, AnimatedBaked, 1));
    let none = EmittedDirectEntries {
        selection: None,
        direct: None,
        animated: None,
    };
    assert!(!none.holds_per_probe(0, StaticLight, 9));

    let bake = MoverDirectBake {
        lights: vec![
            LightEntries {
                namespace: StaticLight,
                light_index: 9,
                entries: vec![entry(0, 4), entry(1, 4)],
            },
            LightEntries {
                namespace: AnimatedBaked,
                light_index: 1,
                entries: vec![entry(1, 2)],
            },
        ],
        ..MoverDirectBake::default()
    };
    let ramps = MoverRecords::new(
        &[mover(4, Vec::new(), false), mover(2, Vec::new(), false)],
        &MoverPoses::default(),
    );
    let section = channel_section(
        &bake,
        &BounceBlocks::default(),
        &two_cells(),
        &ramps,
        &super::super::section::MoverPayloadBars::default(),
        |cell, ns, light| !emitted.holds_per_probe(cell, ns, light),
        |ns| emitted.composes_gated(ns),
    )
    .unwrap()
    .expect("entries make a section");
    let flags: Vec<(MoverLightNamespace, bool, &[u32])> = section
        .direct_record_views()
        .map(|view| {
            (
                view.record.namespace,
                view.record.carries_own_tile,
                view.mover_ids,
            )
        })
        .collect();
    // Cell 0: (static). Cell 1: (static) then (animated).
    assert_eq!(
        flags,
        vec![
            (StaticLight, false, &[4][..]),
            (StaticLight, true, &[4][..]),
            (AnimatedBaked, false, &[2][..]),
        ]
    );
    assert_eq!(section.direct_offsets, vec![0, 1, 3]);
    assert_eq!(section.own_tiles, vec![2; DEFAULT_DELTA_PROBE_F16_STRIDE]);
    assert_eq!(
        section
            .mover_records
            .iter()
            .map(|record| (
                record.mover_id,
                record.ramp_start,
                record.ramp_end,
                record.knots.clone()
            ))
            .collect::<Vec<_>>(),
        vec![
            (2, 0.25, 0.75, vec![0.0, 1.0]),
            (4, 0.25, 0.75, vec![0.0, 1.0])
        ]
    );
    let decoded = MoverProbeChannelSection::from_bytes(&section.to_bytes()).expect("decodes");
    assert_eq!(decoded, section);
}

// No id 45, no namespace-1 record: the renderer composes animated-baked
// records ungated when id 45 is absent, so the compiler writes none. Static
// and bake-only records stay, and a bake whose only entries are animated
// writes no section.
#[test]
fn with_no_id_45_no_animated_baked_record_is_written() {
    use MoverLightNamespace::{AnimatedBaked, BakeOnlyStaticLight, StaticLight};
    let without_id45 = EmittedDirectEntries {
        selection: None,
        direct: None,
        animated: None,
    };
    assert!(!without_id45.composes_gated(AnimatedBaked));
    assert!(without_id45.composes_gated(StaticLight));
    assert!(without_id45.composes_gated(BakeOnlyStaticLight));
    let lights = |namespaces: &[MoverLightNamespace]| MoverDirectBake {
        lights: namespaces
            .iter()
            .map(|&namespace| LightEntries {
                namespace,
                light_index: 1,
                entries: vec![entry(1, 2)],
            })
            .collect(),
        ..MoverDirectBake::default()
    };
    let section = |bake: &MoverDirectBake, emitted: &EmittedDirectEntries<'_>| {
        channel_section(
            bake,
            &BounceBlocks::default(),
            &two_cells(),
            &MoverRecords::new(&[mover(2, Vec::new(), false)], &MoverPoses::default()),
            &super::super::section::MoverPayloadBars::default(),
            |cell, ns, light| !emitted.holds_per_probe(cell, ns, light),
            |ns| emitted.composes_gated(ns),
        )
        .unwrap()
    };
    let namespaces = |section: &MoverProbeChannelSection| -> Vec<MoverLightNamespace> {
        section
            .direct_record_views()
            .map(|view| view.record.namespace)
            .collect()
    };

    let both = lights(&[StaticLight, AnimatedBaked]);
    let kept = section(&both, &without_id45).expect("the static record stays");
    assert_eq!(namespaces(&kept), vec![StaticLight]);
    assert!(
        section(&lights(&[AnimatedBaked]), &without_id45).is_none(),
        "animated-only entries write no section without id 45"
    );

    let animated = AnimatedDirectShDeltaVolumesSection {
        affinity_factor: 4,
        affinity_dims: [2, 1, 1],
        tile_dimension: 6,
        tile_border: 1,
        animation_descriptor_indices: vec![0, 1],
        valid_probe_masks: vec![u64::MAX; 2],
        cell_levels: vec![0, 0],
        affinity_offsets: vec![0, 0, 1],
        affinity_lights: vec![1],
        delta_subblocks: Vec::new(),
    };
    let with_id45 = EmittedDirectEntries {
        selection: None,
        direct: None,
        animated: Some(&animated),
    };
    let kept = section(&both, &with_id45).expect("both records stay");
    assert_eq!(namespaces(&kept), vec![StaticLight, AnimatedBaked]);
}

fn emitted_with<'a>(
    selection: &'a EntityShadowLightsSection,
    direct: &'a DirectShDeltaVolumesSection,
    animated: &'a AnimatedDirectShDeltaVolumesSection,
) -> EmittedDirectEntries<'a> {
    EmittedDirectEntries {
        selection: Some(selection),
        direct: Some(direct),
        animated: Some(animated),
    }
}

// No entry, no section: id 57 is never written empty.
#[test]
fn a_bake_with_no_entry_makes_no_section() {
    let section = channel_section(
        &MoverDirectBake::default(),
        &BounceBlocks::default(),
        &two_cells(),
        &MoverRecords::new(&[], &MoverPoses::default()),
        &super::super::section::MoverPayloadBars::default(),
        |_, _, _| true,
        |_| true,
    )
    .unwrap();
    assert!(section.is_none());
}
