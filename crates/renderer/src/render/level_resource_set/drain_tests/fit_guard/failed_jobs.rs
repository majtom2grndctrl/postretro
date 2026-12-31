//! A change whose generation could not be made whole, as on a device out of
//! memory: what the failed job made is held until the GPU is done with it, and
//! no projection counts a second try beside it.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use super::*;

impl Play {
    /// The creations of `change`'s pools still to fail once made.
    pub(super) fn creations_to_fail(&mut self, change: GuardedChange) -> &mut u32 {
        let level = self.sets.renderer.level_set_mut(change.set).unwrap();
        match change.pools {
            GuardedPools::Lightmap => {
                let stream = level.lightmap_resources.stream_state_mut();
                stream.unwrap().built_creations_to_fail()
            }
            GuardedPools::Sh => {
                let stream = level.sh_streaming.as_mut();
                stream.unwrap().built_creations_to_fail()
            }
            GuardedPools::First => unreachable!("no growth makes a level's first pools"),
        }
    }

    pub(super) fn pool_bytes(&self, change: GuardedChange) -> u64 {
        let family = match change.pools {
            GuardedPools::Sh => Family::Sh,
            _ => Family::Lightmap,
        };
        let ledger = self.sets.renderer.device.ledger();
        ledger.bytes_of(family, change.set.lifetime())
    }
}

/// `ask`'s change makes its generation, fails, and ends in a later try. While
/// the ledger holds what failed, nothing more is made, so at its most the change
/// holds what it was let start for.
fn fails_once_and_peaks_within_projection(
    play: &mut Play,
    change: GuardedChange,
    cause: ChangeCause,
    ask: impl FnOnce(&mut Play),
) {
    let before = play.pool_bytes(change);
    *play.creations_to_fail(change) = 1;
    play.drops_held = true;
    ask(play);
    play.until("the creation fails", |play| {
        *play.creations_to_fail(change) == 0
    });
    let failed = play.pool_bytes(change);
    assert!(failed > before, "{cause:?}: what it made is held");
    play_on(play, 8);
    assert_eq!(
        play.pool_bytes(change),
        failed,
        "{cause:?}: another beside it"
    );
    assert!(
        play.ended.is_empty(),
        "{cause:?}: over while bytes are held"
    );

    play.drops_held = false;
    let over = play.until_over(change);
    assert_eq!(over.cause, cause);
    assert!(
        over.peak_bytes <= over.projected_bytes,
        "{cause:?} held {} of {} projected",
        over.peak_bytes,
        over.projected_bytes
    );
}

#[test]
fn a_change_whose_generation_fails_once_made_peaks_within_its_projection() {
    let test = "a_change_whose_generation_fails_once_made_peaks_within_its_projection";
    let Some(mut play) = Play::guarded(test) else {
        return;
    };
    let set = play.sets.published;
    let lightmap = GuardedChange::lightmap(set);
    for (resize, cause) in [
        (LightmapPoolResize::Regrow(4), ChangeCause::Regrow),
        (LightmapPoolResize::Shrink(3), ChangeCause::Shrink),
    ] {
        fails_once_and_peaks_within_projection(&mut play, lightmap, cause, |play| {
            play.ask_lightmap(set, resize);
        });
    }

    let sh = GuardedChange::sh(set);
    let held = play.sets.renderer.sh_pool_held(set).unwrap();
    let whole = play.whole_sh(set);
    for (resize, cause) in [
        (ShPoolResize::Regrow(whole), ChangeCause::Regrow),
        (ShPoolResize::Shrink(held), ChangeCause::Shrink),
    ] {
        fails_once_and_peaks_within_projection(&mut play, sh, cause, |play| {
            play.sets.renderer.ask_sh_pool_resize(set, resize).unwrap();
        });
    }
}
