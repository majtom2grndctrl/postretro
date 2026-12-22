// The first-person switch weight, read from a connected client's own registry
// while its predicted switch crosses a conditioned link.
// See: context/lib/movement.md §1

use super::*;
use crate::viewmodel::motion::FrameClock;
use crate::viewmodel::motion::signals::weapon_in_hand;
use crate::viewmodel::motion::switch_weight::SwitchWeight;

/// Four evenly paced frames a tick, offset from the tick edges.
const ALPHAS: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
const FRAME_DT: f32 = DT / ALPHAS.len() as f32;
const EPS: f32 = 1.0e-5;

fn active_slot(fixture: &Fixture) -> usize {
    fixture
        .local
        .borrow()
        .get_component::<Inventory>(fixture.local_actors.pawn)
        .unwrap()
        .active_slot
}

fn resolutions(fixture: &Fixture) -> &[netcode::CurrentSwitchResolution] {
    &fixture.switch_receive.as_ref().unwrap().resolutions
}

/// The frames the client draws between this tick and the next.
fn present_tick(fixture: &Fixture, weight: &mut SwitchWeight) -> [f32; ALPHAS.len()] {
    let registry = fixture.local.borrow();
    ALPHAS.map(|alpha| {
        weight.advance(
            weapon_in_hand(&registry, fixture.local_actors.pawn),
            FrameClock {
                tick_dt: DT,
                alpha,
                frame_dt: FRAME_DT,
            },
        )
    })
}

/// The most a smoothstep over `duration_s` moves in one frame.
fn frame_bound(duration_s: f32) -> f32 {
    1.5 * FRAME_DT / duration_s + EPS
}

#[test]
fn predicted_switch_lowers_smoothly_before_the_host_confirms() {
    for lower_ms in [150, 233, 600] {
        let mut fixture = Fixture::with_switch_timing(lower_ms, 200, mandated_link());
        let mut weight = SwitchWeight::default();
        assert_eq!(
            present_tick(&fixture, &mut weight),
            [0.0; 4],
            "rest before the press"
        );
        let bound = frame_bound(lower_ms as f32 / 1000.0);
        let mut last = 0.0;
        let mut seen_unconfirmed = 0.0;
        let mut repointed_at = None;
        for tick in 90..150 {
            fixture.step(tick, if tick == 90 { selecting(1) } else { neutral() });
            let frames = present_tick(&fixture, &mut weight);
            if active_slot(&fixture) == 1 {
                assert_eq!(frames[0], 1.0, "lowerMs={lower_ms}: down at the repoint");
                // The model changes here; what is left is the expiring tick.
                assert!(
                    1.0 - last <= bound * (ALPHAS.len() + 1) as f32,
                    "lowerMs={lower_ms}: {last}"
                );
                repointed_at = Some(tick);
                break;
            }
            for presented in frames {
                assert!(
                    presented >= last && presented - last <= bound,
                    "lowerMs={lower_ms}, tick {tick}: {last} to {presented}"
                );
                last = presented;
            }
            if fixture
                .switch_receive
                .as_ref()
                .unwrap()
                .raw_outcomes
                .is_empty()
            {
                seen_unconfirmed = last;
            }
        }
        let repointed_at = repointed_at.unwrap();
        assert!(
            seen_unconfirmed > 0.05,
            "lowerMs={lower_ms}: visible before any outcome arrives, got {seen_unconfirmed}"
        );
        fixture.idle(repointed_at + 1, 100);
        fixture.assert_settled_selection(1, &["switch-origin", "switch-target"]);
    }
}

#[test]
fn refused_switch_releases_the_lowered_weight_without_a_step() {
    // A dead target ends the owner's lower twice over: the refusal itself, and
    // the host's inventory resend, which can land first and snap it to idle.
    for refusal_lands_first in [true, false] {
        let label = format!("refusal_lands_first={refusal_lands_first}");
        // Long enough that either ending finds the owner still lowering.
        let mut fixture = Fixture::with_switch_timing(250, 200, mandated_link());
        if refusal_lands_first {
            fixture.hold_tuning_updates();
        }
        let target = fixture
            .host
            .borrow()
            .get_component::<Inventory>(fixture.host_actors.pawn)
            .unwrap()
            .wieldables[1]
            .unwrap();
        fixture.host.borrow_mut().despawn(target).unwrap();

        let mut weight = SwitchWeight::default();
        let mut frames = Vec::new();
        let mut ended_at = None;
        for tick in 90..130 {
            fixture.step(tick, if tick == 90 { selecting(1) } else { neutral() });
            let lowering = weapon_in_hand(&fixture.local.borrow(), fixture.local_actors.pawn)
                .unwrap()
                .equip
                .is_some();
            if ended_at.is_none() && !lowering {
                ended_at = Some(frames.len());
                assert_eq!(
                    !resolutions(&fixture).is_empty(),
                    refusal_lands_first,
                    "{label}"
                );
            }
            frames.extend(present_tick(&fixture, &mut weight));
        }

        assert!(
            matches!(
                resolutions(&fixture),
                [netcode::CurrentSwitchResolution::Refused { .. }]
            ),
            "{label}"
        );
        assert_eq!(active_slot(&fixture), 0, "{label}");
        let ended_at = ended_at.unwrap();
        let from = frames[ended_at - 1];
        assert!(
            from > 0.2 && from < 1.0,
            "{label}: ended mid-lower at {from}"
        );
        assert!(
            frames[..ended_at].windows(2).all(|pair| pair[1] >= pair[0]),
            "{label}: rises until it ends"
        );
        let release_frames = (0.1 / FRAME_DT).round() as usize;
        for pair in frames[ended_at - 1..ended_at + release_frames].windows(2) {
            assert!(
                pair[1] <= pair[0] && pair[0] - pair[1] <= from * frame_bound(0.1) + EPS,
                "{label}: {pair:?}"
            );
        }
        assert!(
            frames[ended_at + release_frames - 2] > 0.0,
            "{label}: still releasing just short of 0.1 s"
        );
        assert!(
            frames[ended_at + release_frames - 1..]
                .iter()
                .all(|weight| weight.abs() < EPS),
            "{label}: at rest after 0.1 s"
        );
    }
}
