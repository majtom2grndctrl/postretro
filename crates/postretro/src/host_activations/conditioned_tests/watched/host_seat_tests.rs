// What the host hears of a client's reload: the weapon's own reload sounds, or the
// marks of the clip that stands in for them.
// See: context/lib/networking.md §Host-side remote-pawn presentation

use super::*;
use WeaponClipAction as Action;

const KEYS: [&str; 2] = ["reload_start", "reload_complete"];

#[test]
fn the_host_hears_keys_or_marks_never_both() {
    let others = [Action::Idle, Action::Fire, Action::Draw, Action::PutAway];
    let unplayable = |mut cast: Cast| {
        cast.edit(0, |_, weapon| {
            let reload = weapon.clips.as_mut().unwrap().body.reload.as_mut().unwrap();
            let sound = reload.events["start"].clone();
            reload.events.clear();
            reload.events.insert("missing".to_owned(), sound);
        });
        cast
    };
    let cast = || Cast::new(timed(200, 200));
    for (case, cast, on_body) in [
        ("a clip with marks", cast(), true),
        ("no reload clip", cast().with_clips(0, &others), false),
        ("a mark the clip lacks", unplayable(cast()), false),
        ("no clips", cast().without_clips(), false),
    ] {
        let mut watched = Watched::new(cast, LinkConfig::perfect());
        let index = watched.watch_and_settle(LinkConfig::perfect());
        watched.clear_logs();
        watched.short(0, ReloadStyle::Magazine, 500);
        watched.press(reloading(true), 60);

        let keys: Vec<_> = KEYS.map(|key| format!("switch-origin/keys/{key}")).to_vec();
        let marks: Vec<_> = ["start", "early", "late", "end"]
            .map(|mark| format!("switch-origin/reload_{mark}"))
            .to_vec();
        let log = &watched.host.log;
        assert_eq!(
            log.heard("/keys/"),
            if on_body { vec![] } else { keys },
            "{case}"
        );
        let marks = if on_body { marks } else { vec![] };
        assert_eq!(log.heard("switch-origin/reload_"), marks, "{case}");
        let watcher = &watched.watchers[index].log;
        assert_eq!(
            watcher.heard("/keys/"),
            [""; 0],
            "{case}: never on a client"
        );
        assert_eq!(watcher.heard("switch-origin/reload_"), marks, "{case}");
    }
}

/// Whichever stands in, the reload is still told of to everything else that listens.
#[test]
fn a_silenced_key_still_reports_its_reload() {
    let mut watched = Watched::new(Cast::new(timed(200, 200)), LinkConfig::perfect());
    watched.short(0, ReloadStyle::Magazine, 500);
    let mut told = Vec::new();
    for tick in 0..60 {
        watched.step(reloading(tick == 0));
        told.extend(
            watched
                .fixture
                .weapon_events
                .iter()
                .map(|event| event.address),
        );
    }
    assert_eq!(told, ["reload_started", "reload_completed"]);
}
