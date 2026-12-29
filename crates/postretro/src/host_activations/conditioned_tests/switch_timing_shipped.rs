// The declarations an `App` puts on the wire, read back on the host's transport.
// See: context/lib/networking.md §Combat authority (Remote equip follows client ticks)
use super::speed_fixture::equip;
use super::*;
use crate::startup::lifecycle::tests::test_app;
use sim::EquipDurations;

const TIMINGS: [EquipDurations; 4] = [equip(100, 40), equip(9, 50), equip(0, 300), equip(80, 700)];

/// A connected client `App` holding the fixture's admitted pawn, sending over
/// the fixture's participating transport.
pub(in crate::host_activations::conditioned_tests) struct Shipped {
    pub(in crate::host_activations::conditioned_tests) app: App,
    pub(in crate::host_activations::conditioned_tests) fixture: Fixture,
}

impl Shipped {
    fn new() -> Self {
        Self::over(Fixture::with_slot_timings(TIMINGS, LinkConfig::perfect()))
    }

    pub(in crate::host_activations::conditioned_tests) fn over(mut fixture: Fixture) -> Self {
        let spare = netcode::NetEndpoint::from_role(
            &netcode::NetRole::Connect {
                addr: std::net::SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
            },
            None,
        )
        .unwrap()
        .unwrap();
        let mut endpoint =
            std::mem::replace(&mut fixture.receive.as_mut().unwrap().endpoint, spare);
        let netcode::NetEndpoint::Client { client, .. } = &mut endpoint else {
            unreachable!("the receive endpoint is a client")
        };
        std::mem::swap(&mut fixture.client, client);
        assert!(client.is_participating());
        let mut app = test_app();
        let session = app.session.as_mut().unwrap();
        session.scripting.script_ctx.registry = fixture.local.clone();
        session.net_endpoint = Some(endpoint);
        Self { app, fixture }
    }

    /// The equip pass and declaration of one connected-client frame tick.
    fn tick(&mut self, tick: u32, select: Option<usize>) {
        let command = select.map_or_else(neutral, selecting);
        let equip = crate::client_weapon::client_equip_tick(
            &self.fixture.local,
            &self.fixture.world,
            &self.fixture.zones,
            self.app.session.as_ref().unwrap().net_endpoint.as_ref(),
            Some(self.fixture.local_actors.pawn),
            false,
            &command,
            0.0,
            DT,
        );
        if let Some(switch) = equip.accepted_switch {
            self.app.client_declare_switch(switch, tick);
        }
    }

    /// Every Input message the host receives from the app now.
    pub(in crate::host_activations::conditioned_tests) fn sent(
        &mut self,
    ) -> Vec<wire::ClientMessage> {
        let Some(netcode::NetEndpoint::Client { client, .. }) =
            self.app.session.as_mut().unwrap().net_endpoint.as_mut()
        else {
            unreachable!("the app is a connected client")
        };
        for packet in client.packets_to_send() {
            self.fixture.server.process_packet_from(&packet, CLIENT);
        }
        self.fixture
            .server
            .drain_input(CLIENT)
            .iter()
            .map(|bytes| wire::decode(bytes).unwrap())
            .collect()
    }

    /// Every switch declaration among [`Self::sent`].
    fn received(&mut self) -> Vec<wire::ClientSwitchDeclaration> {
        self.sent()
            .into_iter()
            .filter_map(|message| match message {
                wire::ClientMessage::SwitchDeclaration(declaration) => Some(declaration),
                _ => None,
            })
            .collect()
    }

    /// The one declaration received, without the endpoint's own numbering.
    fn declared(&mut self) -> (u8, u32, wire::SwitchDeclarationKind, EquipDurations) {
        let received = self.received();
        let [declaration] = received.as_slice() else {
            panic!("one press declares once: {received:?}")
        };
        (
            declaration.slot,
            declaration.client_tick,
            declaration.kind,
            equip(declaration.lower_ms, declaration.raise_ms),
        )
    }

    fn active_slot(&self) -> usize {
        self.fixture
            .local
            .borrow()
            .get_component::<Inventory>(self.fixture.local_actors.pawn)
            .unwrap()
            .active_slot
    }
}

#[test]
fn shipped_declaration_carries_the_latched_pair() {
    use wire::SwitchDeclarationKind::Switch;
    let mut shipped = Shipped::new();

    // An ordinary switch, still lowering when it is declared.
    shipped.tick(90, Some(1));
    assert_eq!(shipped.active_slot(), 0);
    assert_eq!(shipped.declared(), (1, 90, Switch, equip(100, 50)));
    for tick in 91..95 {
        shipped.tick(tick, None);
    }
    assert!(shipped.received().is_empty());

    // A re-target on the lower's sixth and last tick: the timer it declares is
    // gone by the time the declaration is built.
    shipped.tick(95, Some(2));
    assert_eq!(shipped.active_slot(), 2);
    assert_eq!(shipped.declared(), (2, 95, Switch, equip(100, 300)));

    // Lowers that end on their own press tick, from a zero and a sub-tick one.
    shipped.tick(96, Some(1));
    assert_eq!(shipped.active_slot(), 1);
    assert_eq!(shipped.declared(), (1, 96, Switch, equip(0, 50)));
    shipped.tick(97, Some(3));
    assert_eq!(shipped.active_slot(), 3);
    assert_eq!(shipped.declared(), (3, 97, Switch, equip(9, 700)));

    // Pressing the weapon in hand declares nothing.
    shipped.tick(98, Some(3));
    assert!(shipped.received().is_empty());

    // Each names the slot a refusal restores.
    let Some(netcode::NetEndpoint::Client {
        pending_switch_declarations,
        ..
    }) = &shipped.app.session.as_ref().unwrap().net_endpoint
    else {
        unreachable!("the app is a connected client")
    };
    assert_eq!(
        pending_switch_declarations
            .iter()
            .map(|pending| pending.rollback_slot)
            .collect::<Vec<_>>(),
        [0, 0, 2, 1]
    );
}

// The app's own press and declaration, at speeds the host sent.
#[test]
fn shipped_declaration_carries_the_pair_latched_at_the_payloads_speed() {
    use wire::SwitchDeclarationKind::Switch;
    let mut fixture = Fixture::with_switch_stat(TIMINGS, LinkConfig::perfect());
    let next = fixture.settle_switch_stat(3.0, 90);
    let quadrupled = fixture.last_received_tuning();
    fixture.settle_switch_stat(1.0, next);
    let mut shipped = Shipped::over(fixture);

    // Speed 2: 100 ms down and 50 ms up run as 50 and 25.
    shipped.tick(300, Some(1));
    assert_eq!(shipped.declared(), (1, 300, Switch, equip(50, 25)));

    // Speed 4 lands under the running lower. A re-target keeps that lower and
    // takes the third weapon's 300 ms raise at the new speed.
    let descriptors = shipped.fixture.descriptors.clone();
    let session = shipped.app.session.as_mut().unwrap();
    session
        .net_endpoint
        .as_mut()
        .unwrap()
        .install_tuning_payload(
            &quadrupled,
            &mut shipped.fixture.local.borrow_mut(),
            &descriptors,
        );
    shipped.tick(301, Some(2));
    assert_eq!(shipped.active_slot(), 0);
    assert_eq!(shipped.declared(), (2, 301, Switch, equip(50, 75)));
    // The lower's third tick ends it. The next press latches both at speed 4.
    shipped.tick(302, None);
    assert_eq!(shipped.active_slot(), 2);
    for tick in 303..310 {
        shipped.tick(tick, None);
    }
    shipped.tick(310, Some(3));
    assert_eq!(shipped.declared(), (3, 310, Switch, equip(0, 175)));
}

#[test]
fn shipped_resync_declares_no_durations() {
    let mut shipped = Shipped::new();
    let pawn = shipped.fixture.local_actors.pawn;
    {
        let mut registry = shipped.fixture.local.borrow_mut();
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.active_slot = 1;
        registry.set_component(pawn, inventory).unwrap();
    }
    // The host's received projection still names slot 0.
    for tick in 90..160 {
        shipped.app.client_observe_active_slot_resync(tick, DT);
    }
    let (slot, _, kind, durations) = shipped.declared();
    assert_eq!(slot, 1);
    assert_eq!(kind, wire::SwitchDeclarationKind::Resync);
    assert_eq!(durations, equip(0, 0));
}
