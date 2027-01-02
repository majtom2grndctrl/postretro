// The sky-control record over the real relay transport: whole in every snapshot, and gone with its level.
// See: context/lib/networking.md §Current contract

use postretro_entities::{EntityRegistry, SlotTable};
use postretro_foundation::{SkyControlMove, SkyControlPath};
use postretro_net::replication::ServerReplication;

use crate::client::ClientReplication;
use crate::command_queue::{HostCommandQueues, MovementOwners};
use crate::replication::ReplicableSet;
use crate::teleport_tests::RelaySession;
use crate::{
    NetworkIdAllocator, ReplicatedSlotIdentity, WeaponOwners, host_replicate,
    sky_controls_from_wire,
};

/// The host's send side, over a level with nothing in it but a sky.
struct Host {
    registry: EntityRegistry,
    allocator: NetworkIdAllocator,
    replication: ServerReplication,
    state_slots: crate::state_slots::HostStateReplication,
    queues: HostCommandQueues,
    last_sent: Option<u32>,
    tick: u32,
}

impl Host {
    fn new() -> Self {
        Self {
            registry: EntityRegistry::new(),
            allocator: NetworkIdAllocator::new(),
            replication: ServerReplication::new(),
            state_slots: crate::state_slots::HostStateReplication::new(),
            queues: HostCommandQueues::new(),
            last_sent: None,
            tick: 0,
        }
    }

    fn send(&mut self, session: &mut RelaySession, moved: &[(String, SkyControlMove)]) {
        self.tick += 2;
        host_replicate(
            &self.registry,
            &SlotTable::new(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            moved,
            &ReplicatedSlotIdentity::default(),
            &mut session.server,
            &mut self.allocator,
            &mut self.replication,
            &mut self.state_slots,
            &ReplicableSet::new(),
            &MovementOwners::new(),
            &WeaponOwners::new(),
            &mut self.queues,
            None,
            self.tick,
            f64::from(self.tick) / 60.0,
            self.tick,
            true,
            &mut self.last_sent,
            &Default::default(),
            &Default::default(),
            None,
        );
        session.relay_to_client();
    }
}

fn received(
    session: &mut RelaySession,
    client: &mut ClientReplication,
) -> Option<Vec<(String, SkyControlMove)>> {
    for bytes in session.client.drain_snapshots() {
        let snapshot = crate::decode_snapshot(&bytes).expect("valid snapshot");
        client.apply_snapshot(&mut EntityRegistry::new(), &snapshot);
    }
    client.take_sky_controls().map(sky_controls_from_wire)
}

fn darkening() -> Vec<(String, SkyControlMove)> {
    let moved = SkyControlMove {
        path: SkyControlPath::Set { from: 1.0, to: 0.0 },
        start_time: 0.05,
        period_ms: 6000.0,
    };
    vec![("power".to_owned(), moved)]
}

// A repeat carries the whole record, so a client needs no earlier snapshot.
#[test]
fn every_snapshot_carries_the_moved_controls_and_an_empty_list_when_none_is() {
    let mut session = RelaySession::participating();
    let mut host = Host::new();
    let mut client = ClientReplication::new();
    host.send(&mut session, &[]);
    assert_eq!(received(&mut session, &mut client), Some(Vec::new()));

    let moved = darkening();
    host.send(&mut session, &moved);
    assert_eq!(received(&mut session, &mut client), Some(moved.clone()));
    let mut joiner = ClientReplication::new();
    host.send(&mut session, &moved);
    assert_eq!(received(&mut session, &mut joiner), Some(moved));
}

#[test]
fn a_client_that_leaves_the_level_holds_no_record_of_it() {
    let mut session = RelaySession::participating();
    let mut host = Host::new();
    let mut client = ClientReplication::new();
    host.send(&mut session, &darkening());
    for bytes in session.client.drain_snapshots() {
        let snapshot = crate::decode_snapshot(&bytes).expect("valid snapshot");
        client.apply_snapshot(&mut EntityRegistry::new(), &snapshot);
    }
    let _ = client.reset_for_level_unload();
    assert_eq!(client.take_sky_controls(), None);
}
