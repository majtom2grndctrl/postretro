// What one client makes of the records it hears, and of the ones it hears twice.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Control)

use super::super::test_fixtures::{close, level, limiter};
use super::*;

const START: [(&str, f32); 2] = [("power", 1.0), ("strike", 0.0)];
const POWER: usize = 0;
const STRIKE: usize = 1;

fn client() -> SkyControls {
    SkyControls::for_level(&level(&START))
}

fn entry(name: &str, moved: SkyControlMove) -> Vec<(String, SkyControlMove)> {
    vec![(name.to_owned(), moved)]
}

fn fade(start_time: f64) -> SkyControlMove {
    SkyControlMove {
        path: SkyControlPath::Set { from: 1.0, to: 0.0 },
        start_time,
        period_ms: 4000.0,
    }
}

fn streak(start_time: f64) -> SkyControlMove {
    SkyControlMove {
        path: SkyControlPath::Play,
        start_time,
        period_ms: 1000.0,
    }
}

fn at(controls: &SkyControls, control: usize, time: f64) -> f32 {
    controls.controls[control].value_at(time)
}

#[test]
fn a_ramp_waits_for_the_hosts_clock_and_then_stands_where_the_host_has_it() {
    let mut client = client();
    client.intake_received(Some(entry("power", fade(10.0))), None, 3.0);
    assert_eq!(at(&client, POWER, 3.0), 1.0, "the clock is not known yet");
    // This client's clock reads 8 s behind the host's: 4 s here is 12 s there.
    client.intake_received(None, Some(-8.0), 4.0);
    assert!(close(at(&client, POWER, 4.0), 0.5));
    assert_eq!(at(&client, POWER, 6.5), 0.0);
}

// Every snapshot repeats the record.
#[test]
fn a_repeat_starts_nothing_over() {
    let mut client = client();
    client.intake_received(Some(Vec::new()), Some(0.0), 0.0);
    client.intake_received(Some(entry("strike", streak(1.0))), Some(0.0), 1.2);
    let calls = client.controls[STRIKE].calls;
    for frame in 1..=10 {
        let now = 1.2 + f64::from(frame) * 0.05;
        // The estimate of the host's clock drifts a little as it goes.
        let offset = 0.001 * f64::from(frame);
        client.intake_received(Some(entry("strike", streak(1.0))), Some(offset), now);
    }
    assert_eq!(client.controls[STRIKE].calls, calls);
    assert!(close(at(&client, STRIKE, 1.7), 0.5), "from when it heard");

    // The same play again is a new one: it starts at another time.
    client.intake_received(Some(entry("strike", streak(1.6))), Some(0.0), 1.8);
    assert_eq!(at(&client, STRIKE, 1.8), 0.0);
}

#[test]
fn a_play_in_the_first_record_rests_and_one_in_the_next_is_drawn() {
    let mut client = client();
    client.intake_received(Some(entry("strike", streak(1.0))), Some(0.0), 1.1);
    for time in [1.1, 1.5, 1.9, 3.0] {
        assert_eq!(at(&client, STRIKE, time), 0.0);
    }
    client.intake_received(Some(entry("strike", streak(5.0))), Some(0.0), 5.1);
    assert!(close(at(&client, STRIKE, 5.6), 0.5));
}

#[test]
fn a_name_this_level_lacks_is_ignored_and_a_level_with_no_sky_holds_nothing() {
    let mut client = client();
    client.intake_received(Some(entry("dust", fade(0.0))), Some(0.0), 2.0);
    assert_eq!(at(&client, POWER, 2.0), 1.0);
    assert_eq!(at(&client, STRIKE, 2.0), 0.0);

    let mut skyless = SkyControls::default();
    skyless.intake_received(Some(entry("power", fade(0.0))), Some(0.0), 2.0);
    assert!(skyless.controls.is_empty());
    assert!(skyless.present(2.0, &limiter(true)).is_none());
}

// The host restarted its level: its record is empty again.
#[test]
fn a_control_the_record_no_longer_names_returns_to_its_start() {
    let mut client = client();
    client.intake_received(Some(entry("power", fade(0.0))), Some(0.0), 2.0);
    client.intake_received(Some(Vec::new()), Some(0.0), 2.1);
    assert_eq!(at(&client, POWER, 2.1), 1.0);
}

#[test]
fn demotion_returns_every_control_and_the_next_record_is_a_joiners_first() {
    let mut client = client();
    client.intake_received(Some(entry("power", fade(0.0))), Some(0.0), 2.0);
    client.reset_received();
    assert_eq!(at(&client, POWER, 2.0), 1.0);
    // The same record again is news to it, and a play in it is not drawn.
    let mut record = entry("power", fade(0.0));
    record.extend(entry("strike", streak(1.8)));
    client.intake_received(Some(record), Some(0.0), 2.0);
    assert!(close(at(&client, POWER, 2.0), 0.5));
    assert_eq!(at(&client, STRIKE, 2.4), 0.0);
}
