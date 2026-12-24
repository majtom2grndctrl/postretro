//! Probe batches out when their level goes: an unload, a level change, a
//! decline, a failed build and a gone stream thread.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency; Streaming frame bounds)

use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;

use super::*;

/// Swap in a water pool whose arrays the device refused: BC6H, which a device
/// made without BC support cannot create. Every copy into it fails its build.
fn break_water_pool(rig: &mut Rig) {
    let mut section = rig.section.clone();
    section.atlas_format = IRRADIANCE_FORMAT_BC6H;
    let scope = rig
        .ctx
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let mut broken = build_pools(&rig.ctx, &section);
    assert!(
        pollster::block_on(scope.pop()).is_some(),
        "the device takes no BC texture"
    );
    std::mem::swap(rig.pools.class_mut(Water), broken.class_mut(Water));
}

// AC 12 (P23, unload and level change): dropping pools with one batch built
// and one queued frees the queued tiles on the stream thread, not here, and
// neither lands in the pools that follow on the same thread.
#[test]
fn an_unload_drops_the_batches_out_on_the_stream_thread_and_none_lands_in_the_next_load() {
    let Some(mut rig) = Rig::new(
        "an_unload_drops_the_batches_out_on_the_stream_thread_and_none_lands_in_the_next_load",
        section(4, 0, 64),
    ) else {
        return;
    };
    let park = rig.thread.park();
    rig.water(play(1.0), &[], &[0]);
    rig.water(play(2.0), &[], &[1]);
    drop(park);
    rig.thread.wait_idle();
    let park = rig.thread.park();
    // Lands probe 0: probe 1's batch is built and waits, the next is queued.
    assert_eq!(rig.water(play(3.0), &[], &[2, 3]), [(0, true)]);
    assert_eq!(rig.pools.stream_requests_out(), 2);
    let row = rig.pools.stream_payload_row();
    let held = row.reserved();
    assert_eq!(held, 2 * rig.tile_bytes(Water));

    let mut next = build_pools(&rig.ctx, &rig.section);
    next.attach_stream(&rig.ctx.device, &rig.thread, &Default::default());
    drop(std::mem::replace(&mut rig.pools, next));
    assert_eq!(row.reserved(), held, "the frame thread freed no tile");
    drop(park);
    rig.thread.wait_idle();
    assert_eq!(row.reserved(), 0, "the stream thread freed them");

    for clock in 4..8 {
        assert!(rig.water(play(clock as f32), &[], &[]).is_empty());
    }
    assert!(rig.pools.stream_landings().is_empty());
    assert!(
        rig.map(Water)
            .iter()
            .all(|entry| *entry == ProbeSlotEntry::NON_RESIDENT)
    );
    for slot in 0..4 {
        assert_eq!(rig.row_holder(Water, slot), None);
    }
}

// AC 12 (P23, decline): the batches out drop, an eviction's among them, so
// every entry that had landed still names its own probe's slot.
#[test]
fn a_decline_drops_the_batches_out_and_leaves_every_entry_on_its_own_tiles() {
    let Some(mut rig) = Rig::new(
        "a_decline_drops_the_batches_out_and_leaves_every_entry_on_its_own_tiles",
        section(4, 0, 64),
    ) else {
        return;
    };
    rig.water(play(1.0), &[], &[0, 1]);
    rig.thread.wait_idle();
    rig.water(play(2.0), &[], &[]);
    let before = rig.map(Water);

    let park = rig.thread.park();
    rig.water(play(3.0), &[], &[2]);
    // Probe 3 would take probe 0's slot behind its eviction.
    rig.water(play(4.0), &[0], &[3]);
    rig.pools.drop_stream_requests();
    assert_eq!(rig.pools.stream_requests_out(), 0);
    let held = rig.pools.stream_payload_bytes();
    assert_eq!(
        held,
        2 * rig.tile_bytes(Water),
        "freed on the stream thread"
    );
    drop(park);
    rig.thread.wait_idle();
    assert_eq!(rig.pools.stream_payload_bytes(), 0);
    for clock in 5..8 {
        assert!(rig.water(play(clock as f32), &[], &[]).is_empty());
    }
    assert_eq!(rig.map(Water), before);
    assert_eq!(rig.row_holder(Water, 0), Some(0));
    assert_eq!(rig.row_holder(Water, 1), Some(1));
}

// AC 5 (P6): a batch whose build fails is a fatal error of the drain that
// finds it and of every later one, not a refusal, and nothing lands after it:
// not the other class's batch built behind it.
#[test]
fn a_failed_build_fails_the_probe_drain_and_nothing_lands_after_it() {
    let Some(mut rig) = Rig::new(
        "a_failed_build_fails_the_probe_drain_and_nothing_lands_after_it",
        section(2, 2, 64),
    ) else {
        return;
    };
    let batch = vec![rig.class(World, &[], &[2])];
    rig.drain(play(1.0), batch);
    rig.thread.wait_idle();
    assert_eq!(rig.drain(play(2.0), Vec::new()), [(2, true)]);
    let (landings, map) = (rig.pools.stream_landings(), rig.map(World));

    break_water_pool(&mut rig);
    let park = rig.thread.park();
    rig.water(play(3.0), &[], &[0]);
    let batch = vec![rig.class(World, &[], &[3])];
    rig.drain(play(4.0), batch);
    drop(park);
    rig.thread.wait_idle();
    for clock in [5.0, 6.0] {
        let failed = rig
            .try_drain(play(clock), Vec::new())
            .expect_err("a failed build is fatal");
        assert!(failed.to_string().contains("wgpu error"), "{failed}");
    }
    assert_eq!(rig.pools.stream_landings(), landings);
    assert_eq!(rig.map(World), map);
    assert!(
        rig.map(Water)
            .iter()
            .all(|entry| *entry == ProbeSlotEntry::NON_RESIDENT)
    );
}

// A gone stream thread is a fatal error of the drain, not a refusal.
#[test]
fn a_gone_stream_thread_fails_the_probe_drain() {
    let Some(mut rig) = Rig::new(
        "a_gone_stream_thread_fails_the_probe_drain",
        section(2, 0, 64),
    ) else {
        return;
    };
    rig.thread.exit();
    // Queued behind the exit, or refused once the thread is gone.
    rig.pools
        .set_stream_landing_policy(LandingPolicy::Synchronous);
    let batch = vec![rig.class(Water, &[], &[0])];
    let failed = rig.try_drain(play(1.0), batch).expect_err("fatal");
    assert!(failed.to_string().contains("gone"), "{failed}");
    assert!(
        rig.try_drain(play(2.0), Vec::new()).is_err(),
        "the stream stays failed"
    );
}
