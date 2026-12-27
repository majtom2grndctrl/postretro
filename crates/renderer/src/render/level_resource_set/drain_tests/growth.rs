//! A set's pool growth, planned resize and staging, each on its own ledger rows
//! and held as that set was told.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows), §12 (Memory Accounting)

use super::*;

/// Demand past an unpublished set's pool grows it, and the bytes the growth
/// added stand on that set's rows until it retires.
fn growth_rows(test: &str, resource: Resource, family: Family) {
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, unpublished) = (sets.published, sets.unpublished);
    for set in [published, unpublished] {
        sets.drain(resource, set, true, &[0]);
    }
    let before = sets.settled_ledger();
    let capacity = |sets: &Sets| match resource {
        Resource::Sh => {
            let snapshot = sets.renderer.sh_residency_snapshot(unpublished).unwrap();
            snapshot.active_capacity_bytes
        }
        _ => {
            let counters = sets.renderer.lightmap_stream_counters(unpublished).unwrap();
            counters.active_pool_bytes.total()
        }
    };
    let capacity_before = capacity(&sets);

    sets.grow(resource, unpublished);
    let grown_by = capacity(&sets) - capacity_before;
    assert!(grown_by > 0, "{resource:?}: the pool grew");
    let rows = |ledger: &MemorySnapshot, set| set_bytes(ledger, Some(family), set);
    // The replaced generation leaves some frames on, once no thread and no
    // submitted work holds it.
    let deadline = Instant::now() + Duration::from_secs(30);
    let grown = loop {
        let ledger = sets.settled_ledger();
        let left = rows(&ledger, unpublished) == rows(&before, unpublished) + grown_by;
        if left || Instant::now() >= deadline {
            break ledger;
        }
        sets.drain(resource, unpublished, false, &[]);
    };
    assert_eq!(
        rows(&grown, unpublished) - rows(&before, unpublished),
        grown_by,
        "{resource:?}: the growth stands on the set's own rows"
    );
    assert_eq!(
        rows(&grown, published),
        rows(&before, published),
        "{resource:?}: and none of it on the published set's"
    );
    assert!(grown.unclaimed.is_empty(), "{:?}", grown.unclaimed);

    sets.renderer
        .publish_level_set(unpublished, PreviousLevelSet::KeepResident);
    assert_eq!(
        rows(&sets.settled_ledger(), unpublished),
        rows(&grown, unpublished),
        "{resource:?}: publishing keeps the rows"
    );
    sets.renderer
        .publish_level_set(published, PreviousLevelSet::Retire);
    assert_eq!(
        set_bytes(&sets.settled_ledger(), None, unpublished),
        0,
        "{resource:?}: retirement takes them"
    );
}

#[test]
fn sh_growth_on_an_unpublished_set_stands_on_its_own_ledger_rows() {
    let test = "sh_growth_on_an_unpublished_set_stands_on_its_own_ledger_rows";
    growth_rows(test, Resource::Sh, Family::Sh);
}

#[test]
fn lightmap_growth_on_an_unpublished_set_stands_on_its_own_ledger_rows() {
    let test = "lightmap_growth_on_an_unpublished_set_stands_on_its_own_ledger_rows";
    growth_rows(test, Resource::Lightmap, Family::Lightmap);
}

// Its replaced generation leaves with its batches, and the memory report,
// which no later drain corrects, says so.
#[test]
fn dropping_a_lightmaps_batches_takes_its_replaced_generation_off_the_report() {
    let test = "dropping_a_lightmaps_batches_takes_its_replaced_generation_off_the_report";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let set = sets.unpublished;
    assert_eq!(sets.drain_lightmap(set, true, &[0]), [0]);
    sets.drain_lightmap(set, false, &[1]);
    while sets.lightmap_held(set) {
        sets.renderer.settle_lightmap_plan(set).unwrap();
        sets.drain_lightmap(set, false, &[]);
    }
    let reported = |sets: &Sets| {
        let level = sets.renderer.level_set(set).unwrap();
        level.lightmap_residency_report.retiring_bytes
    };
    assert!(reported(&sets) > 0, "the growth's old generation");

    sets.renderer.drop_lightmap_batches(set).unwrap();
    assert_eq!(reported(&sets), 0);
}

/// How a growth holds its level is each set's own choice. The set told to make
/// a sized growth wait streams on unheld and asks for no generation, however
/// often its pair comes back, until its growth is permitted; the other set's
/// grows at once.
#[test]
fn a_set_told_to_make_its_growth_wait_does_and_the_other_does_not() {
    let test = "a_set_told_to_make_its_growth_wait_does_and_the_other_does_not";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, unpublished) = (sets.published, sets.unpublished);
    for set in [published, unpublished] {
        sets.drain(Resource::Lightmap, set, true, &[0]);
    }
    let renderer = &mut sets.renderer;
    renderer
        .hold_lightmap_growth(unpublished, GrowthHold::OnceBegun)
        .unwrap();
    renderer.permit_lightmap_growth(unpublished, false).unwrap();

    assert!(
        sets.drain_lightmap(unpublished, false, &[1]).is_empty(),
        "no room"
    );
    while sets.lightmap_held(unpublished) {
        sets.renderer.settle_lightmap_plan(unpublished).unwrap();
        sets.drain_lightmap(unpublished, false, &[]);
    }
    let sets_made = |sets: &Sets| {
        let counters = sets.renderer.lightmap_stream_counters(unpublished).unwrap();
        counters.pool_texture_sets.lightmap
    };
    for _ in 0..4 {
        assert!(sets.drain_lightmap(unpublished, false, &[1]).is_empty());
        assert!(!sets.lightmap_held(unpublished), "a wait holds nothing");
        assert_eq!(sets_made(&sets), 1, "and asks for no generation");
    }
    sets.grow(Resource::Lightmap, published);

    sets.renderer
        .permit_lightmap_growth(unpublished, true)
        .unwrap();
    sets.grow(Resource::Lightmap, unpublished);
    assert_eq!(sets_made(&sets), 2);
}

/// The staging a probe drain makes is the drained set's, not the device's:
/// it leaves with the set.
#[test]
fn a_probe_drains_staging_stands_on_the_drained_sets_rows() {
    let test = "a_probe_drains_staging_stands_on_the_drained_sets_rows";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let unpublished = sets.unpublished;
    let staging = |ledger: &MemorySnapshot| set_bytes(ledger, Some(Family::Staging), unpublished);
    let before = staging(&sets.settled_ledger());
    assert_eq!(sets.drain_probes(unpublished, &[0]), [0]);
    assert!(staging(&sets.settled_ledger()) > before);
}

/// A planned resize costs its set's own ledger rows what it said before it
/// began, at its peak and once it is done, and the published set's nothing.
#[test]
fn a_planned_sh_resize_moves_its_sets_ledger_rows_by_what_it_said() {
    let test = "a_planned_sh_resize_moves_its_sets_ledger_rows_by_what_it_said";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, set) = (sets.published, sets.unpublished);
    for set in [published, set] {
        assert_eq!(sets.drain_sh(set, true, &[0]), [0]);
    }
    sets.land_in_later_drains(Resource::Sh, set);
    let rows = |sets: &Sets, set| set_bytes(&sets.settled_ledger(), Some(Family::Sh), set);
    let others = rows(&sets, published);
    let whole = {
        let level = sets.renderer.level_set(set).unwrap();
        level.sh_streaming.as_ref().unwrap().whole_bound()
    };
    // What the one resident cluster takes: nothing past it is to move.
    let one = sets.renderer.sh_pool_held(set).unwrap();
    assert!(one.dense_slots > 0 && one.dense_slots < whole.dense_slots);
    for resize in [ShPoolResize::Regrow(whole), ShPoolResize::Shrink(one)] {
        let grows = matches!(resize, ShPoolResize::Regrow(_));
        let before = rows(&sets, set);
        sets.renderer.ask_sh_pool_resize(set, resize).unwrap();
        let said = sets.renderer.sh_pool_step(set).unwrap().unwrap();
        assert_eq!(said.added_bytes > said.freed_bytes, grows);
        let mut peak = before;
        let deadline = Instant::now() + Duration::from_secs(30);
        while sets.renderer.take_sh_pool_resize_end(set).unwrap() != Some(ShPoolResizeEnd::Done) {
            let step = sets.renderer.sh_pool_step(set).unwrap();
            assert!(
                Instant::now() < deadline,
                "the resize never ended: {step:?}"
            );
            sets.drain_sh(set, false, &[]);
            peak = peak.max(rows(&sets, set));
        }
        if grows {
            assert_eq!(peak, before + said.added_bytes);
        } else {
            assert!(peak <= before + said.added_bytes);
        }
        assert_eq!(
            rows(&sets, set),
            before + said.added_bytes - said.freed_bytes
        );
        assert_eq!(rows(&sets, published), others);
    }
}
