// Menus on their way to the players they open for, over the same relay.
// See: context/lib/networking.md §Presentation events vs. replicated state

use postretro_foundation::asks::Ask;

use super::*;
use crate::{ClientTimeSync, client_drive_time_sync};

fn dialog(audience: Option<Audience>, commit_target: Option<&str>) -> SystemReactionCommand {
    SystemReactionCommand::PushTree {
        audience,
        tree: "offer".to_string(),
        on_commit: Some("offer.taken".into()),
        commit_target: commit_target.map(str::to_string),
        by_event: true,
    }
}

/// What each client queues for itself out of what its Input lane brought.
fn client_menus(session: &mut Session) -> [Vec<SystemReactionCommand>; 2] {
    session.relay_to_clients();
    let mut frames = session.clients.iter_mut().map(|(_, client)| {
        let _ = client.drain_control();
        let mut time_sync = ClientTimeSync::new();
        let _ = client_drive_time_sync(client, &mut time_sync, 0);
        let queue = SystemCommandQueue::new();
        ingest_open_menus(time_sync.drain_open_menus(), &queue);
        queue.take()
    });
    [frames.next().unwrap(), frames.next().unwrap()]
}

#[test]
fn a_menu_opens_on_exactly_the_machines_of_its_audience() {
    let mut session = Session::new();
    let a = session.seat(CLIENT_A);
    let b = session.seat(CLIENT_B);
    let trigger = trigger_origin(Some(a), vec![Seat(0), b]);
    let player = FireOrigin::HostOnly(FireSubject::PlayerEvent { player: Some(a) });
    let press = FireOrigin::EveryMachine(postretro_entities::MachineSource::Press);
    let nobody = trigger_origin(None, vec![]);
    // The host, A, B.
    let cases = [
        ("trigger", trigger.clone(), None, [false, true, false]),
        (
            "trigger occupants",
            trigger.clone(),
            Some(Audience::Trigger),
            [true, false, true],
        ),
        (
            "trigger everyone",
            trigger,
            Some(Audience::Everyone),
            [true; 3],
        ),
        ("player event", player, None, [false, true, false]),
        ("a button", press, None, [true, false, false]),
        ("nobody's trigger", nobody, None, [false; 3]),
    ];
    for (name, origin, audience, opens) in cases {
        let queue = SystemCommandQueue::new();
        fire_origin(&queue, origin, dialog(audience, None));
        route_player_presentation(&queue, Some(&mut session.server), Some(&session.seats));
        let host = queue.take();
        let [a, b] = client_menus(&mut session);
        for (machine, (actual, opens)) in [host, a, b].into_iter().zip(opens).enumerate() {
            let expected = opens.then(|| dialog(None, None));
            assert_eq!(
                actual,
                Vec::from_iter(expected),
                "{name}: machine {machine}"
            );
        }
    }
}

#[test]
fn a_dialog_that_asks_on_commit_reaches_a_client_with_what_it_asks_for() {
    let mut session = Session::new();
    let a = session.seat(CLIENT_A);
    let offer = SystemReactionCommand::PushTree {
        audience: None,
        tree: "offer".to_string(),
        on_commit: Some(Ask::request("offer.taken").into()),
        commit_target: None,
        by_event: true,
    };
    let queue = SystemCommandQueue::new();
    let player = FireOrigin::HostOnly(FireSubject::PlayerEvent { player: Some(a) });
    fire_origin(&queue, player, offer.clone());
    route_player_presentation(&queue, Some(&mut session.server), Some(&session.seats));
    assert_eq!(client_menus(&mut session), [vec![offer], vec![]]);
}

// Alone, a menu for nobody, or for a player who is not this one, opens nowhere.
#[test]
fn a_menu_for_another_player_does_not_open_for_a_player_alone() {
    let opens = |origin| {
        let queue = SystemCommandQueue::new();
        fire_origin(&queue, origin, dialog(None, None));
        route_player_presentation(&queue, None, None);
        queue.take().len()
    };
    assert_eq!(opens(trigger_origin(Some(Seat(0)), vec![Seat(0)])), 1);
    assert_eq!(opens(trigger_origin(Some(Seat(3)), vec![Seat(3)])), 0);
    assert_eq!(opens(trigger_origin(None, vec![])), 0);
}

// The field is the opener's own slot: a client's keyboard could not fill it.
#[test]
fn text_entry_for_the_hosts_field_is_sent_to_no_client() {
    let log = LogCapture::start();
    let mut session = Session::new();
    let queue = SystemCommandQueue::new();
    fire_origin(
        &queue,
        trigger_origin(None, vec![]),
        dialog(Some(Audience::Everyone), Some("session.hostPassword")),
    );
    route_player_presentation(&queue, Some(&mut session.server), Some(&session.seats));
    assert_eq!(queue.take().len(), 1, "the host's own opens");
    assert_eq!(client_menus(&mut session), [vec![], vec![]]);
    log.assert_logged_once(log::Level::Warn, "session.hostPassword");
}
