// First-person weapon motion as a connected client shows it, from its own
// registry and content, while the host answers over a conditioned link.
// See: context/lib/movement.md §1

use super::*;
use crate::viewmodel::motion::layer::ViewmodelMotion;
use crate::viewmodel::motion::signals::weapon_in_hand;
use crate::viewmodel::motion::{FrameClock, FrameInputs};

/// Four evenly paced frames a tick, offset from the tick edges.
pub(super) const ALPHAS: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
pub(super) const FRAME_DT: f32 = DT / ALPHAS.len() as f32;
const EPS: f32 = 1.0e-5;

pub(super) fn active_slot(fixture: &Fixture) -> usize {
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

/// Four evenly paced frames a tick, as `read` finds the layer after each.
pub(super) fn present_frames<T>(
    fixture: &Fixture,
    motion: &mut ViewmodelMotion,
    read: impl Fn(&ViewmodelMotion) -> T,
) -> [T; ALPHAS.len()] {
    let registry = fixture.local.borrow();
    let mut content = postretro_entities::DataRegistry::default();
    content.entities = fixture.client_descriptors().to_vec();
    std::array::from_fn(|frame| {
        motion.advance(
            &registry,
            &content,
            FrameInputs {
                host_reload: crate::sound_events::ReloadReading::for_local_pawn(
                    &fixture.projection,
                    &registry,
                ),
                ..FrameInputs::quiet(
                    Some(fixture.local_actors.pawn),
                    FrameClock {
                        tick_dt: DT,
                        ticks: u32::from(frame == 0),
                        alpha: ALPHAS[frame],
                        frame_dt: FRAME_DT,
                    },
                )
            },
        );
        read(motion)
    })
}

/// The lowered weights the client draws between this tick and the next.
fn present_tick(fixture: &Fixture, motion: &mut ViewmodelMotion) -> [f32; ALPHAS.len()] {
    present_frames(fixture, motion, ViewmodelMotion::lowered_weight)
}

/// The most a smoothstep over `duration_s` moves in one frame.
fn frame_bound(duration_s: f32) -> f32 {
    1.5 * FRAME_DT / duration_s + EPS
}

#[test]
fn predicted_switch_lowers_smoothly_before_the_host_confirms() {
    for lower_ms in [150, 233, 600] {
        let mut fixture = Fixture::with_switch_timing(lower_ms, 200, mandated_link());
        let mut motion = ViewmodelMotion::default();
        assert_eq!(
            present_tick(&fixture, &mut motion),
            [0.0; 4],
            "rest before the press"
        );
        let bound = frame_bound(lower_ms as f32 / 1000.0);
        let mut last = 0.0;
        let mut seen_unconfirmed = 0.0;
        let mut repointed_at = None;
        for tick in 90..150 {
            fixture.step(tick, if tick == 90 { selecting(1) } else { neutral() });
            let frames = present_tick(&fixture, &mut motion);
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

/// Present ticks from the press at 90, retargeting to slot 2 at `retarget`.
fn switched_frames(retarget: Option<u32>) -> (Fixture, Vec<f32>) {
    let mut fixture = Fixture::with_switch_timing(233, 200, mandated_link());
    let mut motion = ViewmodelMotion::default();
    let mut frames = Vec::new();
    for tick in 90..140 {
        let command = if tick == 90 {
            selecting(1)
        } else if Some(tick) == retarget {
            selecting(2)
        } else {
            neutral()
        };
        fixture.step(tick, command);
        frames.extend(present_tick(&fixture, &mut motion));
    }
    (fixture, frames)
}

#[test]
fn retarget_leaves_the_weight_trajectory_unchanged() {
    let (fixture, expected) = switched_frames(None);
    assert_eq!(active_slot(&fixture), 1);
    for retarget in [91, 95, 100] {
        let (fixture, frames) = switched_frames(Some(retarget));
        assert_eq!(frames, expected, "retarget at {retarget}");
        assert_eq!(active_slot(&fixture), 2, "retarget at {retarget}");
    }
    assert!(expected.contains(&1.0));
}

#[test]
fn refused_switch_releases_the_lowered_weight_without_a_step() {
    // A dead target ends the owner's lower twice over: the refusal itself, and
    // the host's inventory resend, which can land first and snap it to idle.
    // Durations place the ending mid-lower, or mid-raise after the owner's own
    // repoint. The incoming weapon's `raiseMs` never sets the release.
    for (lower_ms, raise_ms, refusal_lands_first) in [
        (250, 200, true),
        (250, 200, false),
        (250, 0, true),
        (250, 1500, true),
        (30, 600, true),
        (30, 1500, true),
    ] {
        let label = format!("{lower_ms}/{raise_ms} ms, refusal first={refusal_lands_first}");
        let mid_raise = lower_ms == 30;
        let mut fixture = Fixture::with_switch_timing(lower_ms, raise_ms, mandated_link());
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

        let mut motion = ViewmodelMotion::default();
        let mut frames = Vec::new();
        let mut ended_at = None;
        for tick in 90..130 {
            fixture.step(tick, if tick == 90 { selecting(1) } else { neutral() });
            let switching = weapon_in_hand(&fixture.local.borrow(), fixture.local_actors.pawn)
                .unwrap()
                .equip
                .is_some();
            if ended_at.is_none() && !switching {
                ended_at = Some(frames.len());
                assert_eq!(
                    !resolutions(&fixture).is_empty(),
                    refusal_lands_first,
                    "{label}"
                );
            }
            if ended_at.is_none() {
                assert!(mid_raise || active_slot(&fixture) == 0, "{label}");
            }
            frames.extend(present_tick(&fixture, &mut motion));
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
        assert!(from > 0.2 && from < 1.0, "{label}: ended at {from}");
        assert_eq!(
            frames[..ended_at].contains(&1.0),
            mid_raise,
            "{label}: only a raise starts from fully lowered"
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

#[test]
fn tuning_install_of_new_durations_mid_transition_moves_nothing() {
    // A press at 90 with 150/200 ms: 95 is mid-lower, 105 mid-raise.
    for install_at in [95, 105] {
        let run = |install: bool| {
            let mut fixture = Fixture::with_switch_timing(150, 200, mandated_link());
            let mut motion = ViewmodelMotion::default();
            let mut frames = Vec::new();
            for tick in 90..130 {
                fixture.step(tick, if tick == 90 { selecting(1) } else { neutral() });
                if install && tick == install_at {
                    let registry = fixture.local.borrow();
                    let hand = weapon_in_hand(&registry, fixture.local_actors.pawn).unwrap();
                    assert!(hand.equip.is_some(), "mid-transition at {tick}");
                    drop(registry);
                    install_durations(&fixture, 900, 900);
                    let registry = fixture.local.borrow();
                    let live = registry
                        .get_component::<WeaponComponent>(hand.weapon)
                        .unwrap();
                    assert_eq!((live.lower_ms, live.raise_ms), (900, 900));
                }
                frames.extend(present_tick(&fixture, &mut motion));
            }
            frames
        };
        let expected = run(false);
        assert_eq!(run(true), expected, "installed at {install_at}");
        assert!(expected.contains(&1.0));
    }
}

/// Install host tuning that gives every weapon the client holds these
/// durations, through the production tuning path.
fn install_durations(fixture: &Fixture, lower_ms: u32, raise_ms: u32) {
    let mut payload = netcode::tuning_payload_for_pawn(
        &fixture.host.borrow(),
        fixture.host_actors.pawn,
        &fixture.descriptors,
        None,
        &postretro_combat_model::EnvironmentTuning {
            level_gravity: 0.0,
            fluids: Default::default(),
            status_names: Vec::new(),
        },
        &[],
        0,
    );
    for wieldable in payload.wieldables.iter_mut().flatten() {
        wieldable.lower_ms = lower_ms;
        wieldable.raise_ms = raise_ms;
    }
    assert!(crate::scripting::builtins::net_descriptor::materialize_net_local_wieldable_inventory_from_tuning(
        "player",
        fixture.client_descriptors(),
        &mut fixture.local.borrow_mut(),
        fixture.local_actors.pawn,
        Some(&payload),
    ));
}

#[test]
fn client_with_other_content_shows_its_own_profile_over_the_hosts_durations() {
    use crate::viewmodel::motion::offset::ViewmodelOffset;
    use postretro_foundation::{
        ENGINE_LOWERED_POSE, ViewmodelMotionDescriptor, ViewmodelMotionGroup, ViewmodelMotionPose,
    };

    let mut own = ViewmodelMotionPose::default();
    own.position_from_center.up = -0.9;
    own.position_from_center.right = 0.25;
    let link = mandated_link();
    let mut fixture =
        Fixture::with_switch_timing_and_client_content(150, 200, link, |descriptors| {
            for weapon in descriptors
                .iter_mut()
                .filter_map(|descriptor| descriptor.weapon.as_mut())
            {
                weapon.lower_ms = 900;
                weapon.raise_ms = 900;
                weapon.viewmodel_motion = Some(ViewmodelMotionDescriptor {
                    lowered: Some(ViewmodelMotionGroup::On(own)),
                    ..Default::default()
                });
            }
        });
    // The same switch on a client whose content is the host's.
    let mut twin = Fixture::with_switch_timing(150, 200, link);
    let mut motions = [ViewmodelMotion::default(); 2];
    let mut lowest = 0.0_f32;
    for tick in 90..130 {
        let command = |tick| if tick == 90 { selecting(1) } else { neutral() };
        fixture.step(tick, command(tick));
        twin.step(tick, command(tick));
        let shown = present_tick(&fixture, &mut motions[0]);
        assert_eq!(
            shown,
            present_tick(&twin, &mut motions[1]),
            "the host's durations at tick {tick}"
        );
        let weight = shown[ALPHAS.len() - 1];
        assert_eq!(
            motions[0].offset(),
            ViewmodelOffset::from_pose(own.scaled(weight))
        );
        assert_eq!(
            motions[1].offset(),
            ViewmodelOffset::from_pose(ENGINE_LOWERED_POSE.scaled(weight))
        );
        lowest = lowest.max(weight);
    }
    assert!(lowest > 0.9);
    assert_eq!(active_slot(&fixture), 1);
}

#[test]
fn vault_lowers_while_a_spared_charge_keeps_charging() {
    use postretro_entities::components::wieldable_state::WieldableState;
    const CLIMB: std::ops::Range<u32> = 514..540;

    let mut fixture = Fixture::new(LinkConfig::perfect(), vault_charged(false, Some(false)));
    fixture.vault_ticks = Some(CLIMB);
    fixture.idle(500, 10);
    let start = token(510, ActivationLane::Secondary);
    let mut motion = ViewmodelMotion::default();
    let mut charging_while_down = 0;
    for tick in 510..560 {
        let vaulting = CLIMB.contains(&tick);
        let pawn = fixture.local_actors.pawn;
        set_vault(&mut fixture.local.borrow_mut(), pawn, vaulting, false);
        if vaulting {
            // The harness's vault never ends; give this one a climb to run.
            let mut registry = fixture.local.borrow_mut();
            let mut movement = registry
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap()
                .clone();
            movement.vault.as_mut().unwrap().duration_ms = CLIMB.len() as f32 * DT * 1000.0;
            let postretro_foundation::MovementState::Vault { elapsed_ms, .. } =
                &mut movement.movement_state
            else {
                unreachable!()
            };
            *elapsed_ms = (tick - CLIMB.start + 1) as f32 * DT * 1000.0;
            registry.set_component(pawn, movement).unwrap();
        }
        fixture.step(tick, held(start.lane, tick == 510));
        let frames = present_tick(&fixture, &mut motion);
        let registry = fixture.local.borrow();
        let weapon = registry
            .get_component::<WeaponComponent>(fixture.local_actors.weapon)
            .unwrap();
        if frames[0] == 1.0 {
            assert!(
                matches!(weapon.state, WieldableState::Charging(_)),
                "tick {tick}: {:?}",
                weapon.state
            );
            charging_while_down += 1;
        }
        if !vaulting {
            assert_eq!(frames[0], 0.0, "tick {tick}");
        }
    }
    assert!(charging_while_down > 5, "{charging_while_down}");
}
