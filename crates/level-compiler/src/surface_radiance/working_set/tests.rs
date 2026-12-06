// The SH base gate's projection terms, priced on hand-built patch sets and light reaches.
// See: context/lib/build_pipeline.md §Compiler pipeline (working-set gate)

use std::collections::HashSet;

use super::*;
use crate::geometry::extract_geometry;
use crate::mover_probe_channel::MoverChannelCost;
use crate::partition::BspTree;

fn no_patches() -> PatchSet {
    let tree = BspTree {
        nodes: Vec::new(),
        leaves: Vec::new(),
    };
    PatchSet::build(&extract_geometry(&[], &tree, &HashSet::new()))
}

fn at(
    patches: &PatchSet,
    light_reach: &[u64],
    probe_dims: [u32; 3],
    bounce_fill: f32,
    budget_bytes: u64,
) -> ShBaseWorkingSetProjection {
    project(
        ProjectionInputs {
            patches,
            patch_build_bytes: Some(0),
            light_reach,
            light_reach_triangles: &vec![0; light_reach.len()],
            animation_table_bytes: 0,
            probe_dims,
            bounce_fill,
            records: RecordCounts::default(),
        },
        budget_bytes,
    )
    .expect("priced")
}

// A map with no static light prices no layer, and with no patch its
// peak is the probe gather's: the dense volume beside the compact
// section, both copies of the compact atlas, and two representations of
// a depth tile per probe (the cap is far above 24 probes).
#[test]
fn no_static_lights_price_no_layer() {
    let patches = no_patches();
    let projection = at(&patches, &[], [4, 3, 2], 0.0, u64::MAX);
    let volume = sh_volume_bytes([4, 3, 2]).unwrap();
    assert_eq!(projection.layer_bytes, 0);
    assert_eq!(projection.bounce_buffer_bytes, 0);
    assert_eq!(
        projection.gather_phase_bytes,
        patches.heap_bytes()
            + volume.layout
            + volume.dense
            + volume.section
            + volume.atlas
            + 2 * depth_tile_bytes(24)
            + projection.ray_record_bytes
    );
    assert_eq!(
        projection.estimated_peak_bytes,
        projection.gather_phase_bytes
    );
}

#[test]
fn layers_price_both_sides_of_every_patch_in_each_lights_range() {
    let patches = no_patches();
    let projection = at(&patches, &[10, 0, 7], [0, 0, 0], 0.0, u64::MAX);
    assert_eq!(
        projection.layer_bytes,
        17 * 2 * size_of::<super::super::layer::LayerEntry>() as u64
    );
    // Each layer resolves beside at least its own size of scratch.
    assert!(projection.layer_phase_bytes >= 2 * projection.layer_bytes);
    assert_eq!(
        projection.estimated_peak_bytes,
        projection.layer_phase_bytes
    );
}

// Fill 0 allocates no later-bounce buffer, so it prices none; any other
// fill prices the previous, next and running front sides of every patch
// and the shared direction set, whatever the fill.
#[test]
fn later_bounce_buffers_price_three_front_sides_per_patch_above_fill_zero() {
    let geometry = super::super::tests::polygon_geometry(&[vec![
        glam::Vec3::new(0.0, 0.0, 0.0),
        glam::Vec3::new(0.0, 0.0, 2.0),
        glam::Vec3::new(2.0, 0.0, 2.0),
        glam::Vec3::new(2.0, 0.0, 0.0),
    ]]);
    let patches = PatchSet::build(&geometry);
    assert_eq!(patches.len(), 16);
    let at = |fill| at(&patches, &[], [0, 0, 0], fill, u64::MAX);
    assert_eq!(at(0.0).bounce_buffer_bytes, 0);
    let expected = 3 * 16 * 12 + u64::from(super::super::bounce::BOUNCE_RAYS_PER_PATCH) * 12;
    assert_eq!(at(0.25).bounce_buffer_bytes, expected);
    assert_eq!(at(1.0).bounce_buffer_bytes, expected);
    assert_eq!(
        at(1.0).bounce_phase_bytes - at(0.0).bounce_phase_bytes,
        expected
    );
}

// A patch set past its cap refuses through the gate by name, before any
// projection: past `u32::MAX` a patch index would truncate. The quad
// holds 16 patches, so a cap of 15 stands in for the real one.
#[test]
fn a_patch_set_past_its_cap_refuses_through_the_gate_by_name() {
    let geometry = super::super::tests::polygon_geometry(&[vec![
        glam::Vec3::new(0.0, 0.0, 0.0),
        glam::Vec3::new(0.0, 0.0, 2.0),
        glam::Vec3::new(2.0, 0.0, 2.0),
        glam::Vec3::new(2.0, 0.0, 0.0),
    ]]);
    let size = super::super::patches::PATCH_SIZE_M;
    assert_eq!(
        PatchSet::build_capped(&geometry, size, 16)
            .expect("16 patches fit a cap of 16")
            .len(),
        16
    );
    let refused: ShBaseWorkingSetGateError = PatchSet::build_capped(&geometry, size, 15)
        .err()
        .expect("16 patches exceed a cap of 15")
        .into();
    assert_eq!(
        refused.to_string(),
        "SH base working-set gate refused before patch shading: the surface radiance cache \
         needs more than 15 patches; a patch index is a u32"
    );
}

/// A one-mover channel cost: a two-pose mover over `valid` probes,
/// re-baking radiance or not.
fn one_mover(radiance: bool, payload_cap: u64) -> MoverChannelCost {
    MoverChannelCost {
        movers: 1,
        radiance_movers: u64::from(radiance),
        scene_bytes: 1,
        valid_probes: 10,
        total_probes: 10,
        depth_cap: 32_768,
        payload_cap,
        ..MoverChannelCost::default()
    }
}

// Movers at `light_bounces` 0 re-bake no radiance, so the price holds no
// copy of bounce one: the sum phase gains only the posed scenes.
#[test]
fn movers_at_light_bounces_0_price_no_bounce_one_copy() {
    let patches = no_patches();
    let base = at(&patches, &[3], [2, 2, 2], 1.0, u64::MAX);
    let mut depth_only = base.clone();
    depth_only
        .price_movers(&one_mover(false, 0), &DirectWindow::default())
        .expect("priced");
    let mut radiance = base.clone();
    radiance
        .price_movers(&one_mover(true, 0), &DirectWindow::default())
        .expect("priced");
    assert_eq!(depth_only.sum_phase_bytes, base.sum_phase_bytes + 1);
    assert_eq!(
        radiance.sum_phase_bytes,
        base.sum_phase_bytes + 1 + base.sum_bytes
    );
}

// A payload cap too large to price refuses by the gate's overflow error,
// never wrapping into a small price or panicking. On a quad's patches,
// caps swept across the top of the range reach every sum the cap feeds
// in the order the gate takes them: each refuses by its own name
// somewhere in the sweep, the mover bake's terms included.
#[test]
fn a_payload_cap_too_large_to_price_refuses_by_name() {
    let geometry = super::super::tests::polygon_geometry(&[vec![
        glam::Vec3::new(0.0, 0.0, 0.0),
        glam::Vec3::new(0.0, 0.0, 2.0),
        glam::Vec3::new(2.0, 0.0, 2.0),
        glam::Vec3::new(2.0, 0.0, 0.0),
    ]]);
    let patches = PatchSet::build(&geometry);
    let base = at(&patches, &[16], [2, 2, 2], 1.0, u64::MAX);
    assert!(base.sum_bytes > 0, "the quad's patches carry a sum");
    let mut refused = std::collections::BTreeSet::new();
    // Under the top by up to 4 MiB, in steps finer than the sum the
    // cold term adds, so no term's overflow window is stepped over.
    let step = (base.sum_bytes / 2).max(1);
    let mut below = 0;
    while below <= 4 << 20 {
        let mut projection = base.clone();
        match projection.price_movers(&one_mover(true, u64::MAX - below), &DirectWindow::default())
        {
            Err(ShBaseWorkingSetGateError::ArithmeticOverflow { calculation }) => {
                refused.insert(calculation);
            }
            other => panic!("cap {below} under the top: {other:?}"),
        }
        below += step;
    }
    // `resident`'s fixed terms are smaller than the id-34 entry's, which
    // the gate takes first, so the entry refuses in its place.
    for calculation in [
        "mover id-34 entry projection",
        "mover pose projection",
        "mover cold projection",
        "mover direct blocks projection",
    ] {
        assert!(
            refused.contains(calculation),
            "{calculation} never refused: {refused:?}"
        );
    }
    assert!(base.carried_bytes(&one_mover(true, u64::MAX)).is_err());
}

#[test]
fn a_budget_one_byte_under_the_prediction_refuses_by_name() {
    let patches = no_patches();
    let peak = at(&patches, &[3], [2, 2, 2], 1.0, 0).estimated_peak_bytes;
    assert!(at(&patches, &[3], [2, 2, 2], 1.0, peak).admit().is_ok());
    let refused = at(&patches, &[3], [2, 2, 2], 1.0, peak - 1);
    let message = refused.admit().unwrap_err().to_string();
    assert!(
        message.starts_with(&format!(
            "SH base working-set gate refused before patch shading: estimated peak {peak} \
             bytes exceeds budget {} bytes",
            peak - 1
        )),
        "{message}"
    );
}

// The later-bounce phase prices the resolved form: eight bytes per patch
// ray and one slot per bucket, none at fill 0, whether or not a cache keeps
// records. A budget every other term fits refuses when the resolved form
// does not, by name, with the term in the message.
#[test]
fn the_later_bounce_phase_prices_the_resolved_patch_rays_and_refuses_past_them() {
    let patches = no_patches();
    let records = RecordCounts {
        patches: 100_000,
        patch_buckets: 40,
        largest_patch_bucket: 2_500,
        workers: 4,
        ..RecordCounts::default()
    };
    let price = |fill: f32, budget: u64| {
        project(
            ProjectionInputs {
                patches: &patches,
                patch_build_bytes: Some(0),
                light_reach: &[],
                light_reach_triangles: &[],
                animation_table_bytes: 0,
                probe_dims: [1, 1, 1],
                bounce_fill: fill,
                records,
            },
            budget,
        )
        .expect("priced")
    };
    let lit = price(1.0, u64::MAX);
    let rays = 100_000 * u64::from(BOUNCE_RAYS_PER_PATCH);
    assert_eq!(
        lit.resolved_ray_bytes,
        crate::surface_radiance::ray_record::resolved_patch_bytes(rays, 40).unwrap()
    );
    assert!(lit.resolved_ray_bytes >= 8 * rays);
    assert_eq!(price(0.0, u64::MAX).resolved_ray_bytes, 0, "fill 0");
    assert!(lit.ray_chunk_memo_bytes > 0);
    assert_eq!(price(0.0, u64::MAX).ray_chunk_memo_bytes, 0, "fill 0");
    assert_eq!(lit.estimated_peak_bytes, lit.bounce_phase_bytes);

    let without = [
        lit.gate_phase_bytes,
        lit.layer_phase_bytes,
        lit.sum_phase_bytes,
        lit.bounce_phase_bytes - lit.resolved_ray_bytes,
        lit.gather_phase_bytes,
        lit.volume_entry_phase_bytes,
    ]
    .into_iter()
    .max()
    .unwrap();
    assert!(without < lit.estimated_peak_bytes);
    assert!(price(1.0, lit.estimated_peak_bytes).admit().is_ok());
    let message = price(1.0, without).admit().unwrap_err().to_string();
    assert!(
        message.starts_with(&format!(
            "SH base working-set gate refused before patch shading: estimated peak {} bytes \
             exceeds budget {without} bytes",
            lit.estimated_peak_bytes
        )),
        "{message}"
    );
    assert!(
        message.contains(&format!(
            "(resolved patch rays {}, ray-chunk memo {})",
            lit.resolved_ray_bytes, lit.ray_chunk_memo_bytes
        )),
        "{message}"
    );
}
