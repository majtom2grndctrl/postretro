//! A level left behind keeps its set until it is freed: what it has queued on
//! the stream and upload threads holds nothing of the level entered up.
//! See: context/lib/boot_sequence.md §3 (Freeing the level left behind) ·
//! context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use super::stream_order::{frame_with_the_thread_held, gate, idle_lane, wait_at};
use super::*;

impl Play {
    /// Take the running level's set out, as a swap does.
    fn leave_the_running_level(&mut self) -> crate::render::RetiredLevelSet {
        let renderer = &mut self.sets.renderer;
        renderer.queue.flush_skipped_frame();
        renderer.retire_active_level_set().expect("a level runs")
    }
}

// Regression: the level left kept the running rank, and its older work went
// first.
#[test]
fn what_a_left_level_queued_goes_behind_the_level_entered() {
    let test = "what_a_left_level_queued_goes_behind_the_level_entered";
    let Some(mut play) = Play::new(test) else {
        return;
    };
    let entered = play.sets.unpublished;
    let old = idle_lane(&play, play.sets.published);
    let new = idle_lane(&play, entered);
    let (held, release) = gate(&old);
    wait_at(&held);
    let (reached, order) = mpsc::channel();
    for (lane, name) in [(&old, "left"), (&new, "entered")] {
        let reached = reached.clone();
        lane.run(Box::new(move || reached.send(name).unwrap()))
            .unwrap();
    }
    let _left = play.leave_the_running_level();
    let renderer = &mut play.sets.renderer;
    renderer.publish_level_set(entered, PreviousLevelSet::KeepResident);
    drop((release, reached));
    assert_eq!(order.iter().collect::<Vec<_>>(), ["entered", "left"]);
}

// Regression: a growth queued as its level was left was built whole, ahead of
// the entered level's own, for a set nothing draws.
#[test]
fn a_left_levels_queued_growth_is_never_built() {
    let test = "a_left_levels_queued_growth_is_never_built";
    for change in [GuardedChange::lightmap, GuardedChange::sh] {
        let Some(mut play) = Play::guarded(test) else {
            return;
        };
        let running = play.sets.published;
        let change = change(running);
        // Nothing may wait on the upload thread from here.
        play.drops_held = true;
        let (held, at_hold) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let uploads = &play.sets.renderer.full().upload_thread;
        let parked = uploads.submit(move |_| {
            held.send(()).unwrap();
            let _ = released.recv();
            Ok(())
        });
        wait_at(&at_hold);

        // The creation job sent takes the count: it is queued.
        *play.creations_to_fail(change) = 1;
        match change.pools {
            GuardedPools::Sh => {
                let whole = ShPoolResize::Regrow(play.whole_sh(running));
                let renderer = &mut play.sets.renderer;
                renderer.ask_sh_pool_resize(running, whole).unwrap();
            }
            _ => play.ask_lightmap(running, LightmapPoolResize::Regrow(4)),
        }
        let deadline = Instant::now() + Duration::from_secs(60);
        while *play.creations_to_fail(change) > 0 {
            assert!(Instant::now() < deadline, "{change:?} is never queued");
            frame_with_the_thread_held(&mut play);
        }

        let before = play.pool_bytes(change);
        let left = play.leave_the_running_level();
        drop(release);
        let wait_for = crate::render::upload_thread::tests::wait_for;
        wait_for(parked).unwrap();
        let uploads = &play.sets.renderer.full().upload_thread;
        wait_for(uploads.submit(|_| Ok(()))).unwrap();
        // No frame ended, so whatever the job made is still counted.
        assert_eq!(play.pool_bytes(change), before, "{change:?}");
        drop(left);
    }
}
