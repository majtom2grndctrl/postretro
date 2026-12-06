//! Admission and byte-order regressions for lazy layer/light metadata.
use super::*;
use crate::pipeline::lightmap_stage::light_tier::LayerLight;
use crate::ray_traversal::TRACER_EPOCH;

fn prepared_at_density(
    geometry: &mut GeometryResult,
    lights: &[MapLight],
    density: f32,
) -> PreparedAtlas {
    lightmap_bake::prepare_atlas_within(
        geometry,
        &StaticBakedLights::from_lights(lights),
        density,
        &[],
        lightmap_bake::BlockOrdering::by_cell_id(2),
        64,
        &BakeControl::unrestricted(),
    )
    .unwrap()
}

// Regression: 1,024 layers × 10,000 lights admitted 7 MiB, then eagerly
// allocated hundreds of MiB of items/hashes before the bounded walk. The
// metadata terms still price that, so the gate predicts the overrun from them
// alone and reports it, with the partitions admitted one at a time; its
// survey of every item keeps no layer-by-light table.
#[test]
fn metadata_gate_reports_high_pair_count_overrun_from_the_other_terms() {
    let lights: Vec<_> = (0..10_000)
        .map(|i| point_light(DVec3::new(i as f64 * 0.01, 3.0, 6.0), [1.0; 3]))
        .collect();
    let mut geometry = quads_in_one_cell(1024);
    let prepared = prepared_at_density(&mut geometry, &lights, 1.0 / 3.0);
    assert_eq!(prepared.layer_count, 1024);
    assert_eq!(prepared.atlas_width, 64);
    assert!(
        prepared
            .layout
            .blocks
            .iter()
            .all(|b| b.width == 40 && b.height == 40)
    );
    let (_, primitives, _) = build_bvh(&geometry).unwrap();
    let static_lights = StaticBakedLights::from_lights(&lights);
    let alpha_lights = AlphaLightsNs::from_lights(&lights);
    let counts = MetadataCounts::new(&static_lights, &alpha_lights, primitives.len());
    let other = predicted_other_terms(&prepared, counts, false);
    // The former estimator's texel terms; the close's scratch term came
    // later.
    let texel_only = other.shadowmask_fill
        + other.shadowmask_encode_scratch
        + other.layer_chart_index
        + other.layer_plane
        + other.sections;
    let budget = 7 * 1024 * 1024;
    assert!(
        texel_only < budget,
        "the former estimator admitted this fixture"
    );
    assert!(other.metadata >= (lights.len() * std::mem::size_of::<blake3::Hasher>()) as u64);
    assert!(other.cache_metadata >= 1024 * 10_000 * 40);
    assert!(other.total() > budget);
    let report = gate_at(&prepared, &lights, counts, false, budget);
    assert!(report.overrun());
    assert_eq!(report.share, 0, "the other terms alone pass the budget");
    assert_eq!(report.other_terms, other.total());
    assert_eq!(report.over_share_items, 1024 * 10_000);
    let largest = report.largest.expect("every item is surveyed");
    assert_eq!(report.predicted_total(), other.total() + largest.bytes);
    assert_eq!(
        report,
        gate_at(&prepared, &lights, counts, false, budget),
        "the survey is deterministic"
    );
}

#[test]
fn lazy_pairs_and_streamed_memos_keep_legacy_order_and_keys() {
    let lights = vec![
        point_light(DVec3::new(6.0, 3.0, 6.0), [1.0; 3]),
        point_light(DVec3::new(20.0, 3.0, 6.0), [0.5; 3]),
        point_light(DVec3::new(34.0, 3.0, 6.0), [0.25; 3]),
    ];
    let mut geometry = quads_in_one_cell(3);
    let prepared = prepared_at_density(&mut geometry, &lights, 0.25);
    let (_, primitives, _) = build_bvh(&geometry).unwrap();
    let shared = SharedAtlas {
        charts: &prepared.charts,
        placements: &prepared.placements,
        atlas_width: prepared.atlas_width,
        atlas_height: prepared.atlas_height,
        layout: &prepared.layout,
    };
    let static_lights = StaticBakedLights::from_lights(&lights);
    let layer_lights: Vec<_> = static_lights
        .entries()
        .iter()
        .map(LayerLight::new)
        .collect();
    let prefixes = super::super::light_entries::stage_keys(
        &layer_lights,
        &shared,
        &primitives,
        &geometry,
        0.25,
        4,
        PENUMBRA_FLOOR_DEFAULT,
        &crate::texel_footprint::EmbeddedEmitters::default(),
        &BakeControl::unrestricted(),
    )
    .prefixes;
    let old_pairs: Vec<_> = (0..prepared.layer_count)
        .flat_map(|layer| (0..lights.len()).map(move |light| (layer, light)))
        .collect();
    let items = LayerItems::all(prepared.layer_count, lights.len());
    assert_eq!(
        (0..items.len()).map(|i| items.get(i)).collect::<Vec<_>>(),
        old_pairs
    );
    let listed: Vec<_> = old_pairs
        .iter()
        .copied()
        .filter(|(_, light)| *light != 1)
        .collect();
    let selected = LayerItems::listed(&listed);
    assert_eq!(
        (0..selected.len())
            .map(|i| selected.get(i))
            .collect::<Vec<_>>(),
        listed
    );
    let dense: Vec<_> = old_pairs
        .iter()
        .map(|&(layer, light)| {
            lightmap_layer::layer_input_hash(
                layer_lights[light].light,
                &shared,
                &primitives,
                &geometry,
                0.25,
                4,
                PENUMBRA_FLOOR_DEFAULT,
                TRACER_EPOCH,
                layer,
            )
        })
        .collect();
    assert_eq!(
        layer_hashes(&prefixes, prepared.layer_count).collect::<Vec<_>>(),
        dense
    );

    // The old section helper folded the dense layer-major matrix verbatim;
    // the texel-step threshold, the cut map and the tracer epoch follow the
    // encode settings.
    let mut old_section = blake3::Hasher::new();
    old_section.update(&lightmap_layer::LAYER_FORMAT_VERSION.to_le_bytes());
    old_section.update(&(dense.len() as u32).to_le_bytes());
    for hash in &dense {
        old_section.update(hash);
    }
    old_section.update(&lightmap_layer::atlas_layout_fingerprint(&shared));
    old_section.update(&0.25f32.to_le_bytes());
    old_section.update(&[0]);
    old_section.update(&2u32.to_le_bytes());
    old_section.update(&TEXEL_STEP_THRESHOLD.to_bits().to_le_bytes());
    // Then the cut map: its count, then each cut's parent, range and segments.
    old_section.update(&(prepared.cut_parents.len() as u32).to_le_bytes());
    for cut in &prepared.cut_parents {
        old_section.update(&cut.parent.to_le_bytes());
        old_section.update(&(cut.faces.start as u32).to_le_bytes());
        old_section.update(&(cut.faces.end as u32).to_le_bytes());
        for [u, v] in &cut.own {
            for bound in [u.start, u.end, v.start, v.end] {
                old_section.update(&bound.to_le_bytes());
            }
        }
    }
    old_section.update(&TRACER_EPOCH.to_le_bytes());
    // Coded planes append the codec identity.
    postretro_level_format::coded_plane::CodecIdentity::current(
        postretro_level_format::coded_plane::BlockCodec::Zstd,
    )
    .fold_into(&mut old_section);
    assert_eq!(
        *old_section.finalize().as_bytes(),
        lightmap_layer::section_input_hash(
            layer_hashes(&prefixes, prepared.layer_count),
            &shared,
            0.25,
            false,
            2,
            TEXEL_STEP_THRESHOLD,
            &prepared.cut_parents,
            TRACER_EPOCH,
            postretro_level_format::coded_plane::CodecIdentity::current(
                postretro_level_format::coded_plane::BlockCodec::Zstd
            ),
        )
    );

    let alpha = AlphaLightsNs::from_lights(&lights);
    let eligible = shadowmask_bake::owner_eligible_lights(&static_lights, &alpha, None);
    let mut old_mask = blake3::Hasher::new();
    old_mask.update(&lightmap_layer::LAYER_FORMAT_VERSION.to_le_bytes());
    old_mask.update(&16u32.to_le_bytes()); // Existing memo's lit-texel floor.
    old_mask.update(&(shared.charts.len() as u64).to_le_bytes());
    old_mask.update(&(eligible.len() as u32).to_le_bytes());
    for light in &eligible {
        old_mask.update(&light.spec_index.to_le_bytes());
        old_mask.update(&[u8::from(light.promoted)]);
        for layer in 0..prepared.layer_count {
            old_mask.update(&dense[layer as usize * lights.len() + light.source_index]);
        }
    }
    for word in [
        prepared.atlas_width,
        prepared.atlas_height,
        prepared.layer_count,
        0,
        TRACER_EPOCH,
    ] {
        old_mask.update(&word.to_le_bytes());
    }
    postretro_level_format::coded_plane::CodecIdentity::current(
        postretro_level_format::coded_plane::BlockCodec::Zstd,
    )
    .fold_into(&mut old_mask);
    assert_eq!(
        *old_mask.finalize().as_bytes(),
        shadowmask_bake::shadowmask_atlas_input_hash(
            &eligible,
            &|source, layer| lightmap_layer::LayerKeyContext::layer_hash(&prefixes[source], layer),
            shared.charts.len(),
            prepared.atlas_width,
            prepared.atlas_height,
            prepared.layer_count,
            &[],
            TRACER_EPOCH,
            postretro_level_format::coded_plane::CodecIdentity::current(
                postretro_level_format::coded_plane::BlockCodec::Zstd
            ),
        )
    );
}
