// Instance buffer layout and dynamic-offset window tests.

use postretro_foundation::ParticleBlend;
use postretro_render_cpu::smoke::SPRITE_INSTANCE_SIZE;

use super::super::bindings::{STORAGE_DYNAMIC_OFFSET_ALIGNMENT, align_up_to_dynamic_offset};
use super::super::upload::{FrameLayout, SpriteCollectionDraw, plan_frame_layout};

/// A dummy packed slice of `n` sprite instances (contents irrelevant to the
/// layout planner — only the byte length matters).
fn packed(n: usize) -> Vec<u8> {
    vec![0u8; n * SPRITE_INSTANCE_SIZE]
}

fn additive<'a>(collection: &'a str, instances: &'a [u8]) -> SpriteCollectionDraw<'a> {
    SpriteCollectionDraw {
        collection,
        blend: ParticleBlend::Additive,
        instances,
    }
}

#[test]
fn align_up_rounds_to_256_byte_boundary() {
    assert_eq!(align_up_to_dynamic_offset(0), 0);
    assert_eq!(align_up_to_dynamic_offset(1), 256);
    assert_eq!(align_up_to_dynamic_offset(256), 256);
    assert_eq!(align_up_to_dynamic_offset(257), 512);
    // One 32-byte instance still pads up to a full 256-byte region.
    assert_eq!(align_up_to_dynamic_offset(SPRITE_INSTANCE_SIZE), 256);
}

#[test]
fn plan_layout_empty_or_all_zero_returns_none() {
    assert!(plan_frame_layout(&[]).is_none());
    let empty: Vec<u8> = Vec::new();
    assert!(plan_frame_layout(&[additive("smoke", &empty)]).is_none());
}

/// The capacity the buffer must reach for a given frame layout, computed the
/// same way `upload_instances` does from a monotonic window. Mirrors the growth
/// math so the layout tests can assert the binding contract without a GPU.
fn required_capacity(layout: &FrameLayout, prior_window: u64) -> (u64, usize) {
    let window = prior_window.max(layout.frame_max_region as u64);
    (window, layout.last_offset + window as usize)
}

#[test]
fn plan_layout_single_collection_starts_at_zero_with_full_count() {
    let bytes = packed(10);
    let layout = plan_frame_layout(&[additive("smoke", &bytes)]).unwrap();
    assert_eq!(layout.placements.len(), 1);
    assert_eq!(layout.placements[0].offset, 0);
    assert_eq!(layout.placements[0].live_count, 10);
}

#[test]
fn plan_layout_offsets_are_256_aligned_and_non_overlapping() {
    // 10 instances = 320 bytes → padded to 512; next region starts at 512.
    let a = packed(10);
    let b = packed(3);
    let layout = plan_frame_layout(&[additive("smoke", &a), additive("spark", &b)]).unwrap();
    let placements = &layout.placements;
    assert_eq!(placements.len(), 2);
    assert_eq!(placements[0].offset, 0);
    assert_eq!(placements[1].offset, 512);
    for p in placements {
        assert_eq!(
            p.offset as usize % STORAGE_DYNAMIC_OFFSET_ALIGNMENT,
            0,
            "every collection's dynamic offset must be 256-byte aligned",
        );
    }
    // Region 0 spans bytes [0, 320) of live data within its 512-byte padded
    // region, so region 1 at offset 512 cannot overlap it.
    assert!(placements[1].offset as usize >= a.len());
}

#[test]
fn plan_layout_single_collection_exceeds_old_4096_cap_without_truncation() {
    // The old buffer silently truncated a collection to 4096 sprites. The
    // planner preserves the full count and reserves a region large enough to
    // hold all of them.
    let count = 9000;
    let bytes = packed(count);
    let layout = plan_frame_layout(&[additive("smoke", &bytes)]).unwrap();
    assert_eq!(layout.placements[0].live_count, count as u32);
    // A fresh pass would seed its window at the 256-byte alignment unit;
    // `upload_instances` raises it to this frame's `frame_max_region`.
    let (_window, capacity) = required_capacity(&layout, STORAGE_DYNAMIC_OFFSET_ALIGNMENT as u64);
    assert!(
        capacity >= count * SPRITE_INSTANCE_SIZE,
        "buffer capacity must hold every live sprite, not just 4096",
    );
}

#[test]
fn plan_layout_capacity_covers_min_binding_size_window_at_every_offset() {
    // The group-6 BGL declares `min_binding_size = SPRITE_INSTANCE_SIZE`
    // (one instance stride). This is the shader-side floor on the bound
    // window — NOT the dynamic-offset gate (see the note in `SmokePass::new`).
    // The capacity must still clear that floor for *every* collection's
    // offset, so each region holds at least one instance. The per-collection
    // padded region (≥ 256 B) the capacity reserves dominates the 32-byte
    // floor, so this holds by construction; the test pins it so a future
    // capacity-formula change can't silently violate the binding contract.
    let a = packed(10);
    let b = packed(3);
    let c = packed(50);
    let layout = plan_frame_layout(&[
        additive("smoke", &a),
        additive("spark", &b),
        additive("dust", &c),
    ])
    .unwrap();
    let (_window, capacity) = required_capacity(&layout, STORAGE_DYNAMIC_OFFSET_ALIGNMENT as u64);
    for p in &layout.placements {
        assert!(
            p.offset as usize + SPRITE_INSTANCE_SIZE <= capacity,
            "offset {} + min_binding_size {} must fit in capacity {}",
            p.offset,
            SPRITE_INSTANCE_SIZE,
            capacity,
        );
    }
}

#[test]
fn plan_layout_capacity_covers_the_largest_collection_window() {
    // The dynamic-offset bind-group window is sized to the largest region,
    // so the reported capacity must cover `last_offset + largest_window`
    // even when the largest collection is not last.
    let big = packed(100); // 3200 B → padded 3328 (13 × 256)
    let small = packed(2); // 64 B → padded 256
    let layout = plan_frame_layout(&[additive("big", &big), additive("small", &small)]).unwrap();
    let last = layout.placements.last().unwrap();
    let largest_window = align_up_to_dynamic_offset(100 * SPRITE_INSTANCE_SIZE);
    // The window is the largest region even when it is not the last
    // collection; capacity must cover `last_offset + window`.
    let (window, capacity) = required_capacity(&layout, STORAGE_DYNAMIC_OFFSET_ALIGNMENT as u64);
    assert_eq!(window as usize, largest_window);
    assert_eq!(capacity, last.offset as usize + largest_window);
}

/// THE regression guard for the whole-buffer dynamic-offset bug. With
/// `as_entire_binding()` the bound window equals the whole buffer, so
/// wgpu derives `maximum_dynamic_offset = buffer.size - window = 0` and
/// rejects every collection past offset 0. The fix binds an explicit window
/// (`upload_instances`'s monotonic high-water mark) so capacity is sized to
/// `last_offset + window`. This test pins, for a multi-collection frame,
/// that the window/capacity math `upload_instances` uses keeps every dynamic
/// offset legal:
///   - `last_offset + window <= capacity` (window fits, invariant 2), and
///   - `maximum_dynamic_offset = capacity - window >= every placement.offset`
///     (every collection's offset is admissible, wgpu's exact gate).
///
/// Also checks the window itself is 256-aligned (storage size alignment,
/// invariant 3) so the bound `size` is a legal storage binding size.
#[test]
fn dynamic_offset_never_exceeds_maximum_for_every_collection() {
    // A spread of collection sizes (largest is NOT last) so the window is
    // driven by an interior collection and the gate is non-trivial.
    let a = packed(7); // 224 B → padded 256
    let big = packed(300); // 9600 B → padded 9728 (38 × 256)
    let c = packed(40); // 1280 B → padded 1280 (5 × 256)
    let d = packed(1); // 32 B → padded 256
    let layout = plan_frame_layout(&[
        additive("a", &a),
        additive("big", &big),
        additive("c", &c),
        additive("d", &d),
    ])
    .unwrap();

    // Seed the prior window the way a fresh `SmokePass` does: one alignment
    // unit. `upload_instances` raises it to this frame's `frame_max_region`.
    let (window, capacity) = required_capacity(&layout, STORAGE_DYNAMIC_OFFSET_ALIGNMENT as u64);

    // Window is a legal storage binding size (multiple of 256) and fits.
    assert_eq!(
        window as usize % STORAGE_DYNAMIC_OFFSET_ALIGNMENT,
        0,
        "bound window must be a multiple of the 256-byte storage alignment",
    );
    assert!(
        layout.last_offset + window as usize <= capacity,
        "last_offset {} + window {} must fit in capacity {} (invariant 2)",
        layout.last_offset,
        window,
        capacity,
    );

    // wgpu's gate: every collection's dynamic offset must be
    // <= maximum_dynamic_offset = capacity - window.
    let maximum_dynamic_offset = capacity - window as usize;
    for p in &layout.placements {
        assert!(
            p.offset as usize <= maximum_dynamic_offset,
            "collection '{}' offset {} exceeds maximum_dynamic_offset {} \
             (capacity {} - window {})",
            p.collection,
            p.offset,
            maximum_dynamic_offset,
            capacity,
            window,
        );
    }
}
