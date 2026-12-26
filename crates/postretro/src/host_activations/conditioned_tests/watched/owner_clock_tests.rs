// One clock for a reload the host runs: the HUD's meter, the view's clip and the dip
// that stands in for it, at any frame rate and over any link.
// See: context/lib/networking.md §Combat authority · §Time sync

use super::owner_tests::{ACROSS, dips_right, phase};
use super::*;
use WeaponClipAction as Action;

const RATES: [f64; 3] = [30.0, 60.0, 144.0];

fn jittery() -> LinkConfig {
    LinkConfig {
        delay: 50,
        jitter: 40,
        ..LinkConfig::perfect()
    }
}

/// The first frame from which what `moving` reads has come to rest for good.
fn rests(seen: &[owner::Seen], moving: impl Fn(&owner::Seen) -> bool) -> f64 {
    let last = seen.iter().rposition(moving).expect("it moved");
    seen[last + 1].at
}

#[test]
fn the_meter_ends_with_the_clip_or_the_dip() {
    for link in [delayed(75), lossy(), jittery()] {
        for fps in RATES {
            for resolves in [true, false] {
                a_reload_ends_on_one_frame(link, fps, resolves);
            }
        }
    }
}

fn a_reload_ends_on_one_frame(link: LinkConfig, fps: f64, resolves: bool) {
    let label = format!("{fps} fps, a clip {resolves}, {link:?}");
    let mut cast = Cast::new(timed(200, 200));
    if !resolves {
        cast = cast.with_view(0, &[]);
    }
    dips_right(&mut cast, 0);
    let mut watched = Watched::new(cast, link);
    watched.owner.fps = fps;
    watched.idle(120);
    watched.short(0, ReloadStyle::Magazine, 1000);
    watched.owner.clear();
    let since = watched.now();
    watched.press(reloading(true), 140);
    let (record, _) = watched.actions_since(since)[0];
    let seen = &watched.owner.seen;
    let still = seen[0].frame.moved;

    let meter = |seen: &owner::Seen| seen.frame.meter.1;
    let ended = rests(seen, meter);
    let shows = |seen: &owner::Seen| match resolves {
        true => seen.action() == Some(Action::Reload),
        false => (seen.frame.moved.w_axis.x - still.w_axis.x) > ACROSS - 1.0e-6,
    };
    let rested = rests(seen, shows);
    assert_eq!(ended, rested, "{label}: they end on one frame");
    let moved = |seen: &owner::Seen| shows(seen) || seen.frame.moved != still;
    let began = seen.iter().position(moved).unwrap();
    assert!(
        began.abs_diff(seen.iter().position(meter).unwrap()) <= 1,
        "{label}"
    );

    // They advance together, and never back.
    let mut last = 0.0;
    for seen in seen.iter().filter(|seen| meter(seen)) {
        let (progress, _) = seen.frame.meter;
        assert!(progress >= last, "{label}: {progress} after {last}");
        last = progress;
        let expected = phase(&record, seen.frame.tick.unwrap());
        assert!((progress - expected).abs() < 1.0e-3, "{label}");
        if resolves {
            let (_, time) = seen.clip().unwrap();
            assert!(
                (time - progress).abs() < 1.0e-3,
                "{label}: {time}, {progress}"
            );
        }
    }
    assert!(last > 0.9, "{label}: it ran to {last}");
}

/// The meter of one shell starts from the clip's start, for each.
#[test]
fn each_shell_fills_the_meter_with_its_clip() {
    for link in [delayed(75), lossy(), jittery()] {
        for fps in RATES {
            let label = format!("{fps} fps, {link:?}");
            let mut watched = Watched::new(Cast::new(timed(200, 200)), link);
            watched.owner.fps = fps;
            watched.idle(120);
            watched.short(0, ReloadStyle::PerShell, 320);
            watched.owner.clear();
            watched.press(reloading(true), 140);
            let mut fell = 0;
            let mut last = 0.0;
            for seen in &watched.owner.seen {
                let (progress, active) = seen.frame.meter;
                assert_eq!(active, seen.action() == Some(Action::Reload), "{label}");
                if !active {
                    continue;
                }
                let (_, time) = seen.clip().unwrap();
                assert!(
                    (time - progress).abs() < 1.0e-3,
                    "{label}: {time}, {progress}"
                );
                fell += usize::from(progress < last);
                last = progress;
            }
            assert_eq!(fell, 2, "{label}: once for each shell after the first");
        }
    }
}
