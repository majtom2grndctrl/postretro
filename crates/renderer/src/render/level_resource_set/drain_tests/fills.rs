//! What an unpublished set's drains fill, keep when it publishes, and drop when
//! it is released, beside a published set left as it was.
//! See: context/lib/rendering_pipeline.md §3 (Per-load sets, Stream by key)

use super::*;
use crate::render::stream_thread::without_waiting;

fn fills_alone(test: &str, resource: Resource) {
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, unpublished) = (sets.published, sets.unpublished);
    assert_eq!(sets.drain(resource, published, true, &[0]), [0]);
    let running = sets.reading(resource, published);
    let empty = sets.reading(resource, unpublished);

    assert_eq!(sets.drain(resource, unpublished, true, &[0]), [0]);
    assert_eq!(
        sets.reading(resource, published),
        running,
        "{resource:?}: the published set is as it was"
    );
    let filled = sets.reading(resource, unpublished);
    assert_ne!(filled.0, empty.0, "{resource:?}: the drained set filled");
    assert_ne!(filled.1, empty.1, "{resource:?}: and its table names it");

    sets.renderer
        .publish_level_set(unpublished, PreviousLevelSet::KeepResident);
    assert_eq!(
        sets.reading(resource, unpublished),
        filled,
        "{resource:?}: publishing keeps what it holds"
    );
}

#[test]
fn an_sh_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it() {
    let test = "an_sh_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it";
    fills_alone(test, Resource::Sh);
}

#[test]
fn a_lightmap_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it() {
    let test = "a_lightmap_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it";
    fills_alone(test, Resource::Lightmap);
}

#[test]
fn a_probe_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it() {
    let test = "a_probe_drain_fills_an_unpublished_set_alone_and_publishing_keeps_it";
    fills_alone(test, Resource::Probes);
}

/// `resource` asked for on both sets with the stream thread held, then the
/// unpublished set released: the release returns while the thread is held,
/// the thread builds one batch, and it lands on the set that asked for it.
fn released_lanes(test: &str, resource: Resource) {
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let (published, unpublished) = (sets.published, sets.unpublished);
    for set in [published, unpublished] {
        sets.open_for_play(resource, set);
    }
    sets.renderer.full().stream_thread.take_work();
    let park = sets.renderer.full().stream_thread.park();
    for set in [unpublished, published] {
        assert!(sets.drain(resource, set, false, &[0]).is_empty());
    }
    let (open, waited) = without_waiting(park, || {
        sets.renderer.release_level_set(unpublished);
        sets.open_work(unpublished)
    });
    assert!(!waited, "{resource:?}: the release waits on no thread");
    assert!(open > 0, "{resource:?}: its lane could still build");

    let ledger = sets.settled_ledger();
    let work = sets.renderer.full().stream_thread.take_work();
    assert_eq!(
        work.encoders_finished, 1,
        "{resource:?}: the released set's queued batch is never built"
    );
    assert_eq!(
        set_bytes(&ledger, None, unpublished),
        0,
        "{resource:?}: nothing of the released set is left"
    );
    assert_eq!(sets.open_work(unpublished), 0, "{resource:?}");
    let mut landed = Vec::new();
    for _ in 0..8 {
        landed.extend(sets.drain(resource, published, false, &[]));
        sets.renderer.full().stream_thread.wait_idle();
    }
    assert_eq!(landed, [0], "{resource:?}: the other set's work lands");
}

#[test]
fn releasing_an_unpublished_set_drops_its_sh_batch_and_the_published_ones_lands() {
    let test = "releasing_an_unpublished_set_drops_its_sh_batch_and_the_published_ones_lands";
    released_lanes(test, Resource::Sh);
}

#[test]
fn releasing_an_unpublished_set_drops_its_lightmap_batch_and_the_published_ones_lands() {
    let test = "releasing_an_unpublished_set_drops_its_lightmap_batch_and_the_published_ones_lands";
    released_lanes(test, Resource::Lightmap);
}

#[test]
fn releasing_an_unpublished_set_drops_its_probe_batch_and_the_published_ones_lands() {
    let test = "releasing_an_unpublished_set_drops_its_probe_batch_and_the_published_ones_lands";
    released_lanes(test, Resource::Probes);
}

// A creation queued when its level goes has made nothing yet, so the ledger
// alone reads that level as gone while its job still waits to run.
#[test]
fn a_released_level_has_not_left_while_its_growth_waits_on_the_upload_thread() {
    let test = "a_released_level_has_not_left_while_its_growth_waits_on_the_upload_thread";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let set = sets.unpublished;
    let wait_until = |what: &str, done: &mut dyn FnMut() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < deadline, "{what}: never happened");
        }
    };
    // The first cluster grows the fixture's pool. What that replaced goes
    // before the thread is held, so it cannot stand in for the job below.
    assert_eq!(sets.drain_sh(set, true, &[0]), [0]);
    sets.land_in_later_drains(Resource::Sh, set);
    wait_until("the first growth's end", &mut || {
        sets.drain_sh(set, false, &[]);
        sets.settled_bytes(set).1 == 0
    });

    let (reached, held) = mpsc::channel();
    let (resume, resumed) = mpsc::channel::<()>();
    sets.renderer.full().upload_thread.submit_then(
        move |_| {
            let _ = reached.send(());
            let _ = resumed.recv();
            Ok(())
        },
        |_| {},
    );
    held.recv().expect("the upload thread reaches the hold");
    let idle = sets.open_work(set);
    sets.drain_sh_growth_until(set, |sets, _| sets.open_work(set) > idle);

    sets.settled_ledger();
    assert!(sets.renderer.release_level_set(set));
    wait_until("the released level's bytes leaving", &mut || {
        sets.settled_bytes(set) == (0, 0)
    });
    assert_eq!(sets.open_work(set), 1, "its creation, still queued");
    assert!(!sets.renderer.level_set_has_left(set));

    resume.send(()).expect("the held job waits");
    wait_until("the released level's end", &mut || {
        sets.settled_ledger();
        sets.renderer.level_set_has_left(set)
    });
    assert_eq!(sets.open_work(set), 0);
    assert_eq!(sets.settled_bytes(set), (0, 0));
}

/// The batch out on an unpublished set as it publishes lands on it after.
#[test]
fn a_batch_out_at_publish_lands_on_the_published_set() {
    let test = "a_batch_out_at_publish_lands_on_the_published_set";
    let Some(mut sets) = Sets::new(test) else {
        return;
    };
    let unpublished = sets.unpublished;
    let all = [Resource::Sh, Resource::Lightmap, Resource::Probes];
    for resource in all {
        sets.open_for_play(resource, unpublished);
    }
    let park = sets.renderer.full().stream_thread.park();
    for resource in all {
        assert!(sets.drain(resource, unpublished, false, &[0]).is_empty());
    }
    sets.renderer
        .publish_level_set(unpublished, PreviousLevelSet::Retire);
    drop(park);
    for resource in all {
        let mut landed = Vec::new();
        for _ in 0..8 {
            sets.renderer.full().stream_thread.wait_idle();
            landed.extend(sets.drain(resource, unpublished, false, &[]));
        }
        assert_eq!(landed, [0], "{resource:?}");
    }
}
