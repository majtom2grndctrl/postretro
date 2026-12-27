// The swing a connected `App` runs: what it shows, and what it sends its host.

use super::super::switch_timing::{
    shipped::Shipped,
    speed_fixture::{SpeedJoin, equip},
};
use super::*;

/// The fixture has settled its pawn by here.
const START: u32 = 90;

/// A 60 degree arc open for 250 ms: ticks 0 to 15.
fn sweeping() -> WeaponDescriptor {
    blade(json!({
        "trigger": "press", "recoveryMs": 300,
        "sounds": { "fire": "swing", "impact": "cut" },
        "steps": [{
            "kind": "strike", "name": "sweep", "arc": 60,
            "swingMs": 400, "window": { "startMs": 0, "endMs": 250 },
        }],
    }))
}

/// A connected `App` with the blade in hand and a body at each of `bearings`,
/// degrees to its left. Returns the network ids it knows them by.
fn armed(bearings: &[f32]) -> (Shipped, Vec<u32>) {
    let mut shipped = holding(|kinds| arm(kinds, "switch-origin", sweeping()));
    let stands = {
        let registry = shipped.fixture.local.borrow();
        let pawn = shipped.fixture.local_actors.pawn;
        registry.get_component::<Transform>(pawn).unwrap().position
    };
    let mut ids = Vec::new();
    for (index, &bearing) in bearings.iter().enumerate() {
        let mut registry = shipped.fixture.local.borrow_mut();
        let body = registry.spawn(Transform {
            position: stands + at(bearing, 1.5),
            ..Default::default()
        });
        let hitbox = Hitbox {
            half_extents: Vec3::splat(0.1),
            offset: Vec3::ZERO,
        };
        registry.set_component(body, health(Some(hitbox))).unwrap();
        let network = wire::NetworkId(9000 + index as u32);
        let session = shipped.app.session.as_mut().unwrap();
        let Some(netcode::NetEndpoint::Client { replication, .. }) = session.net_endpoint.as_mut()
        else {
            unreachable!("the app is a connected client")
        };
        replication.map_remote_entity_for_test(network, body, "dummy");
        ids.push(network.0);
    }
    (shipped, ids)
}

/// A connected `App` whose weapons `edit` replaced.
fn holding(edit: fn(&mut [postretro_entities::EntityTypeDescriptor])) -> Shipped {
    let join = SpeedJoin {
        edit: Some(edit),
        ..Default::default()
    };
    let fixture = Fixture::with_switch_stat_join([equip(0, 0); 4], LinkConfig::perfect(), join);
    Shipped::over(fixture)
}

/// What one frame of the app showed and sent.
#[derive(Default)]
struct Frame {
    ticks: std::ops::Range<u32>,
    activations: usize,
    impacts: usize,
    bursts: usize,
    /// Each declaration's tick and the bodies it names.
    declared: Vec<(u32, Vec<u32>)>,
}

/// Swing over `ticks`, turning 10 degrees a tick to the left, in frames of
/// `ticks_a_frame`. No answer from the host ever arrives.
fn swing(shipped: &mut Shipped, ticks: u32, ticks_a_frame: u32) -> Vec<Frame> {
    let mut frames = Vec::new();
    for first in (0..ticks).step_by(ticks_a_frame as usize) {
        let ticks = first..first + ticks_a_frame;
        for offset in ticks.clone() {
            let app = &mut shipped.app;
            app.camera.yaw = (10.0 * offset as f32).to_radians();
            let mut command = if offset == 0 { press() } else { neutral() };
            command.movement.facing_yaw = app.camera.yaw;
            app.run_client_predicted_tick(true, |app| {
                app.predict_client_weapon_command(&mut command, START + offset, DT, false);
                None
            });
        }
        let app = &mut shipped.app;
        let aim = app.presented_aim_pose(1.0);
        let mut shown = Vec::new();
        app.run_client_fire_path_post_loop(DT * ticks_a_frame as f32, 0.0, aim, &mut shown);
        let mut bursts = Vec::new();
        shipped
            .fixture
            .local
            .borrow_mut()
            .drain_impact_particle_requests_into(&mut bursts);
        let count = |address| shown.iter().filter(|cue| cue.address == address).count();
        frames.push(Frame {
            ticks,
            activations: count("activate"),
            impacts: count("impact"),
            bursts: bursts.len(),
            declared: shipped
                .sent()
                .into_iter()
                .filter_map(|message| match message {
                    wire::ClientMessage::HitDeclaration(made) => Some((
                        made.client_tick - START,
                        made.records.iter().map(|record| record.target).collect(),
                    )),
                    _ => None,
                })
                .collect(),
        });
    }
    frames
}

#[test]
fn shipped_melee_client_shows_and_declares_each_contact_on_its_own_tick() {
    for ticks_a_frame in [1, 2, 5] {
        let (mut shipped, ids) = armed(&[0.0, 50.0, 90.0]);
        let frames = swing(&mut shipped, 30, ticks_a_frame);
        let declared: Vec<_> = frames
            .iter()
            .flat_map(|frame| frame.declared.clone())
            .collect();
        // The arc's edge runs 30 degrees ahead of the yaw.
        let expected = [(0, vec![ids[0]]), (2, vec![ids[1]]), (6, vec![ids[2]])];
        assert_eq!(declared, expected, "{ticks_a_frame} ticks a frame");
        for frame in &frames {
            let contacts = frame.declared.len();
            assert!(
                frame
                    .declared
                    .iter()
                    .all(|(at, _)| frame.ticks.contains(at))
            );
            assert_eq!(frame.impacts, contacts, "{:?}", frame.ticks);
            assert_eq!(frame.bursts, contacts, "{:?}", frame.ticks);
        }
        let activations: usize = frames.iter().map(|frame| frame.activations).sum();
        assert_eq!((frames[0].activations, activations), (1, 1));
        assert_eq!(
            shipped.app.client_predicted_shots.kept_for_test(),
            1,
            "it waits for its verdict"
        );
    }
}

#[test]
fn shipped_melee_client_declares_two_bodies_met_on_one_tick_together() {
    let (mut shipped, ids) = armed(&[-10.0, 10.0]);
    let frames = swing(&mut shipped, 30, 1);
    let declared: Vec<_> = frames
        .iter()
        .flat_map(|frame| frame.declared.clone())
        .collect();
    let [(0, mut named)] = <[_; 1]>::try_from(declared).unwrap() else {
        panic!("both are met on the press's tick")
    };
    named.sort_unstable();
    assert_eq!(named, ids);
    assert_eq!(frames[0].impacts, 1);
}

#[test]
fn shipped_melee_client_that_meets_nobody_declares_nothing() {
    let (mut shipped, _) = armed(&[-90.0]);
    let frames = swing(&mut shipped, 30, 1);
    assert!(frames.iter().all(|frame| frame.declared.is_empty()));
    assert_eq!(frames.iter().map(|frame| frame.impacts).sum::<usize>(), 0);
    assert_eq!(frames[0].activations, 1);
    assert_eq!(shipped.app.client_predicted_shots.kept_for_test(), 0);
}

// Regression: a charge kept to a frame's second tick read its trigger as down there,
// though it was up, and held on with nothing to let go of it.
#[test]
fn shipped_client_lets_go_of_a_tapped_charge_kept_to_a_frames_second_tick() {
    use crate::frame_loop::tapped_triggers_tests::{charged_blade, run_frame, tap};
    use crate::input::Action;

    for wait in 17..26 {
        let mut shipped = holding(|kinds| {
            let blade: WeaponDescriptor = serde_json::from_value(charged_blade()).unwrap();
            arm(kinds, "switch-origin", blade.validate().unwrap());
        });
        let hand = |shipped: &Shipped| {
            let registry = shipped.fixture.local.borrow();
            let (_, weapon) = crate::local_active_wieldable(&registry).unwrap();
            let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
            let live = weapon.state.activation_cursor().map(|cursor| cursor.token);
            (live, weapon.finished_strike)
        };
        let app = &mut shipped.app;
        tap(app, Action::Shoot, 1);
        for _ in 1..wait {
            run_frame(app, &[], 1);
        }
        let (_, first) = hand(&shipped);
        assert!(first.is_some(), "fixture: the first tap swings");
        tap(&mut shipped.app, Action::Shoot, 2);
        for _ in 0..40 {
            run_frame(&mut shipped.app, &[], 1);
        }
        let (live, second) = hand(&shipped);
        assert_eq!(live, None, "after {wait}");
        assert_ne!(second, first, "after {wait}");
    }
}
