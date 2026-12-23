// The bodies a client predicts against, from the host's records: the same ones the
// host's own movement reads, standing where the client last drew them.
// See: context/lib/movement.md §6 (Body spacing) · context/lib/networking.md

use glam::{Vec2, Vec3};
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{EntityId, EntityRegistry, HealthDescriptor, Transform};
use postretro_foundation::PlayerMovementComponent;
use postretro_net::replication::ServerReplication;
use postretro_net::wire::{self, NetworkId};
use postretro_sim::body_spacing::BodySnapshot;

use super::ClientReplication;
use crate::kinematic_mover::MoverTickStateTable;
use crate::movement::body_spacing::{BodyKind, BodySize, NearBodies, min_body_distance};
use crate::predict_reconcile_harness_test_fixtures::{component, net_slot_provenance};
use crate::replication::{ReplicableSet, produce_owned_snapshots};
use crate::{HostCommandQueues, MovementOwners, NetworkIdAllocator};

const CLIENT: u64 = 7;

/// A host and the one client it replicates to, over encoded snapshots.
struct Session {
    host: EntityRegistry,
    replicable: ReplicableSet,
    allocator: NetworkIdAllocator,
    owners: MovementOwners,
    replication: ServerReplication,
    registry: EntityRegistry,
    client: ClientReplication,
}

impl Session {
    fn new() -> Self {
        let mut replication = ServerReplication::new();
        replication.register_client(CLIENT);
        Self {
            host: EntityRegistry::new(),
            replicable: ReplicableSet::new(),
            allocator: NetworkIdAllocator::new(),
            owners: MovementOwners::new(),
            replication,
            registry: EntityRegistry::new(),
            client: ClientReplication::new(),
        }
    }

    fn player(&mut self, position: Vec3) -> EntityId {
        let id = self.host.spawn(at(position));
        self.host.set_component(id, component()).unwrap();
        self.host.set_component(id, net_slot_provenance()).unwrap();
        self.host.set_component(id, health(100.0)).unwrap();
        self.replicable.register(id);
        id
    }

    fn own_pawn(&mut self, position: Vec3) -> EntityId {
        let id = self.player(position);
        self.owners.set(id, CLIENT);
        id
    }

    fn npc(&mut self, position: Vec3, radius: f32, height: f32) -> EntityId {
        let id = self.host.spawn(at(position));
        let agent = AgentComponent::new(radius, height, 0.4, 3.0);
        self.host.set_component(id, agent).unwrap();
        self.host.set_component(id, health(100.0)).unwrap();
        self.replicable.register(id);
        id
    }

    fn network_id(&mut self, id: EntityId) -> NetworkId {
        self.allocator.stamp(id)
    }

    /// Send the host's state at `tick`. The client acks it, so the next one
    /// carries only what changed since.
    fn send(&mut self, tick: u32) {
        self.replication.ingest_tick(produce_owned_snapshots(
            &self.host,
            &self.replicable,
            &mut self.allocator,
            &self.owners,
            &HostCommandQueues::new(),
        ));
        let raw = self.replication.encode_for_client(CLIENT, tick).unwrap();
        let snapshot = crate::decode_snapshot(&wire::encode(&raw)).unwrap();
        let ack = self
            .client
            .apply_snapshot(&mut self.registry, &snapshot)
            .ack
            .unwrap();
        self.replication.apply_ack(
            CLIENT,
            ack.latest_snapshot_sequence,
            &ack.entity_baselines,
            &ack.despawn_tombstones,
        );
    }

    /// Draw remotes at `render_tick`, as a frame does.
    fn draw(&mut self, render_tick: f64) {
        self.client
            .sample_into_registry(&mut self.registry, render_tick, 0.0, 1.0);
    }

    /// The bodies the client reads for a pawn that stands as the host's does.
    fn read(&self, pawn: EntityId) -> NearBodies {
        self.client.near_bodies(
            &MoverTickStateTable::default(),
            self.host
                .get_component::<PlayerMovementComponent>(pawn)
                .unwrap(),
            self.host.get_component::<Transform>(pawn).unwrap().position,
        )
    }

    fn set_health(&mut self, id: EntityId, current: f32) {
        self.host.set_component(id, health(current)).unwrap();
    }
}

fn at(position: Vec3) -> Transform {
    Transform {
        position,
        ..Transform::default()
    }
}

fn health(current: f32) -> HealthComponent {
    let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
        max: 100.0,
        ..Default::default()
    });
    health.current = current;
    health
}

/// Where the client's pawn stands.
const SPOT: Vec3 = Vec3::new(4.0, 1.21, -2.0);

/// Sizes, kinds, places and the way out of a shared spot all match the host's own
/// list. Entity ids and network ids run opposite ways here, as they may in play,
/// so ordering by network id would send the client the wrong way.
#[test]
fn the_client_reads_the_bodies_the_host_reads() {
    for own_first in [true, false] {
        let mut session = Session::new();
        let mut spawned = Vec::new();
        let mut own = None;
        if own_first {
            own = Some(session.own_pawn(SPOT));
        }
        let mate = session.player(SPOT);
        spawned.push(mate);
        // Unlike sizes: a crouched teammate, and two builds of NPC.
        let mut crouched = component();
        crouched.capsule.half_height *= 0.5;
        session.host.set_component(mate, crouched).unwrap();
        spawned.push(session.npc(SPOT, 0.35, 1.8));
        spawned.push(session.npc(SPOT + Vec3::X, 0.9, 3.0));
        let own = own.unwrap_or_else(|| session.own_pawn(SPOT));
        spawned.push(own);
        spawned.sort_by_key(|id| std::cmp::Reverse(id.to_raw()));
        let stamped: Vec<u32> = spawned.iter().map(|id| session.network_id(*id).0).collect();
        assert!(stamped.is_sorted(), "network ids run against entity ids");

        session.send(10);
        let read = session.read(own);
        assert_eq!(read, BodySnapshot::take(&session.host).near(own));
        assert_eq!(read.as_slice().len(), 3, "own pawn first: {own_first}");
        let shared = read
            .as_slice()
            .iter()
            .filter(|near| near.body.centre == SPOT)
            .count();
        assert_eq!(shared, 2, "a teammate and an NPC on the pawn's own spot");
    }
}

/// Joining in progress: before the client's own pawn has a record there is
/// nothing to keep a distance from, whoever else is known.
#[test]
fn nothing_is_read_before_the_own_pawns_first_record() {
    let mut session = Session::new();
    let npc = session.npc(SPOT, 0.35, 1.8);
    let pawn = session.player(SPOT + Vec3::X);
    assert_eq!(session.read(pawn), NearBodies::EMPTY, "no snapshot yet");
    session.send(10);
    assert!(
        session
            .client
            .entity_for_network_id(session.allocator.network_id_for_entity(npc).unwrap())
            .is_some()
    );
    assert_eq!(session.read(pawn), NearBodies::EMPTY, "no pawn of its own");

    session.own_pawn(SPOT);
    session.send(12);
    assert!(!session.read(pawn).as_slice().is_empty());
}

/// A body stands where the last frame drew it: not at the newest pose a snapshot
/// brings, and in one place for every tick of a frame.
#[test]
fn a_body_stands_where_the_last_frame_drew_it() {
    let mut session = Session::new();
    let pawn = session.own_pawn(SPOT);
    let start = SPOT + Vec3::Z * 2.0;
    let npc = session.npc(start, 0.35, 1.8);
    let read_x = |session: &Session| session.read(pawn).as_slice()[0].body.centre.x;
    session.send(10);
    session.draw(10.0);
    session
        .host
        .set_component(npc, at(start + Vec3::X))
        .unwrap();
    session.send(20);
    assert_eq!(read_x(&session), start.x, "a snapshot alone moves nobody");
    session.draw(15.0);
    assert!((read_x(&session) - (start.x + 0.5)).abs() < 1.0e-5);
    assert_eq!(session.read(pawn), session.read(pawn));
}

/// Dying, going down, despawning and unloading each clear the space taken up, the
/// first two through a delta that carries nothing else.
#[test]
fn a_body_goes_when_the_host_says_so() {
    let mut session = Session::new();
    let pawn = session.own_pawn(SPOT);
    let mate = session.player(SPOT + Vec3::X);
    let npc = session.npc(SPOT - Vec3::X, 0.35, 1.8);
    let kinds = |session: &Session| -> Vec<BodyKind> {
        let mut kinds: Vec<_> = session
            .read(pawn)
            .as_slice()
            .iter()
            .map(|near| near.body.size.kind)
            .collect();
        kinds.sort_by_key(|kind| *kind == BodyKind::Npc);
        kinds
    };
    let both = [BodyKind::Player, BodyKind::Npc];
    session.send(10);
    session.draw(10.0);
    assert_eq!(kinds(&session), both);

    session.set_health(npc, 0.0);
    session.send(12);
    assert_eq!(kinds(&session), [BodyKind::Player], "the NPC died");
    session.set_health(mate, 0.0);
    session.send(14);
    assert!(kinds(&session).is_empty(), "the teammate went down");
    session.set_health(mate, 100.0);
    session.set_health(npc, 100.0);
    session.send(16);
    session.draw(16.0);
    assert_eq!(kinds(&session), both, "back in play");

    // Its own pawn down: it keeps no distance from anyone.
    session.set_health(pawn, 0.0);
    session.send(18);
    assert!(kinds(&session).is_empty(), "the client's pawn went down");
    session.set_health(pawn, 100.0);
    session.send(20);
    assert_eq!(kinds(&session), both);

    // A host enemy's removal waits for the render tick; its space does not.
    let network_id = session.network_id(npc);
    session.client.cache_remote_ai_enemy(network_id, true);
    session.host.despawn(npc).unwrap();
    session.replicable.unregister(npc);
    session.send(22);
    assert!(
        session.client.entity_for_network_id(network_id).is_some(),
        "the enemy is still drawn"
    );
    assert_eq!(kinds(&session), [BodyKind::Player], "but takes up no space");
    session.host.despawn(mate).unwrap();
    session.replicable.unregister(mate);
    session.send(24);
    assert!(kinds(&session).is_empty(), "the teammate left");

    session.npc(SPOT + Vec3::X, 0.35, 1.8);
    session.send(26);
    session.draw(26.0);
    assert_eq!(kinds(&session), [BodyKind::Npc]);
    session.client.reset_for_level_unload();
    assert!(kinds(&session).is_empty(), "the level unloaded");
}

/// A teammate back in play is still drawn where they went down until the render
/// tick reaches the record that brought them back. Nothing is solid there
/// meanwhile, nor where a new enemy is not drawn yet.
#[test]
fn a_body_that_starts_to_take_up_space_waits_to_be_drawn_there() {
    let mut session = Session::new();
    let pawn = session.own_pawn(SPOT);
    let mate = session.player(SPOT + Vec3::X);
    session.send(10);
    assert_eq!(session.read(pawn).as_slice().len(), 1, "no clock yet");
    session.draw(4.0);
    let read = session.read(pawn);
    assert_eq!(
        read.as_slice().len(),
        1,
        "the clock starts behind: {read:?}"
    );
    session.draw(10.0);

    session.set_health(mate, 0.0);
    session.send(12);
    assert_eq!(session.read(pawn), NearBodies::EMPTY, "down at once");

    let respawned = SPOT - Vec3::X;
    session.set_health(mate, 100.0);
    session.host.set_component(mate, at(respawned)).unwrap();
    session.npc(SPOT + Vec3::Z, 0.35, 1.8);
    session.send(20);
    session.draw(19.0);
    assert_eq!(session.read(pawn), NearBodies::EMPTY, "not drawn there yet");
    // A record that changes nothing keeps the wait where it was.
    session.send(22);
    session.draw(20.0);
    let read = session.read(pawn);
    assert_eq!(read.as_slice().len(), 2);
    assert!(
        read.as_slice()
            .iter()
            .any(|near| near.body.centre.distance(respawned) < 1.0e-4),
        "{read:?}"
    );

    // Its own pawn is drawn where it is predicted, so it never waits.
    session.set_health(pawn, 0.0);
    session.send(24);
    assert_eq!(session.read(pawn), NearBodies::EMPTY);
    session.set_health(pawn, 100.0);
    session.send(26);
    assert_eq!(session.read(pawn).as_slice().len(), 2);
}

/// The size on the wire is the live one: a teammate who crouches frees the height
/// they no longer fill, one whose reach grows takes more room, and an NPC of
/// another build keeps its own distance.
#[test]
fn a_size_change_reaches_the_client() {
    let mut session = Session::new();
    let pawn = session.own_pawn(SPOT);
    let mate = session.player(SPOT + Vec3::X);
    session.send(10);
    let standing = session.read(pawn).as_slice()[0].body;
    let mut crouched = component();
    crouched.capsule.half_height *= 0.5;
    crouched.capsule.spacing_radius = Some(0.75);
    session.host.set_component(mate, crouched).unwrap();
    session.send(12);
    let low = session.read(pawn).as_slice()[0].body;
    assert!(low.half_extent < standing.half_extent);
    assert_eq!(low.size, standing.size.reaching(Some(0.75)));

    session.npc(SPOT - Vec3::X * 0.5, 0.9, 3.0);
    session.send(14);
    let wide = session.read(pawn).as_slice()[0].body;
    let offset = wide.centre - SPOT;
    assert!(
        Vec2::new(offset.x, offset.z).length()
            < min_body_distance(BodySize::player(0.4), wide.size)
    );
    assert_eq!(wide.size, BodySize::npc(0.9));
}
