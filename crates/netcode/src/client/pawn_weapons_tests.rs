// What a client takes from its snapshots of a pawn's weapon, and the clock its own
// pawn's is drawn on.
// See: context/lib/networking.md §Host-side remote-pawn presentation

use postretro_net::replication::{EntitySnapshot, ServerReplication};
use postretro_net::wire::{
    self, SnapshotMessage, WireGroundRef, WireMovementState, WirePlayerMovementState,
    WireTransform, WireWeaponAction, WireWeaponActionKind,
};

use super::*;
use crate::client::ApplyOutcome;
use crate::pawn_weapons::PawnWeaponState;

const PAWN: NetworkId = NetworkId(7);
const RELOAD: WireWeaponAction = WireWeaponAction {
    kind: WireWeaponActionKind::Reload,
    start_tick: 12,
    duration_ms: 500,
};

fn transform() -> ComponentPayload {
    ComponentPayload::Transform(WireTransform {
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    })
}

fn movement() -> ComponentPayload {
    movement_on(WireGroundRef::World)
}

fn movement_on(ground: WireGroundRef) -> ComponentPayload {
    ComponentPayload::PlayerMovementState(WirePlayerMovementState {
        life_state: 255,
        life_state_elapsed_ticks: 0,
        life_state_table_revision: 0,
        assistable: false,
        teleport: Default::default(),
        knockback_velocity: [0.0; 3],
        push_velocity: [0.0; 3],
        velocity: [0.0; 3],
        ground,
        air_jumps_remaining: 1,
        air_dashes_remaining: 1,
        dash_cooldown_ms: 0.0,
        air_ticks: 0,
        movement_state: WireMovementState::Normal,
        coyote_timer_ms: 0.0,
        jump_buffer_timer_ms: 0.0,
        jump_spent: false,
        swim_reentry_latched: false,
        capsule_half_height: 0.8,
        capsule_eye_height: 1.5,
        aim_pitch: 0.0,
    })
}

struct Peer {
    registry: EntityRegistry,
    client: ClientReplication,
    sequence: u32,
}

impl Peer {
    fn new() -> Self {
        Self {
            registry: EntityRegistry::new(),
            client: ClientReplication::new(),
            sequence: 0,
        }
    }

    /// Receive one snapshot of the pawn: its baseline first, deltas after.
    fn receive(
        &mut self,
        server_tick: u32,
        local_player: bool,
        components: Vec<ComponentPayload>,
        weapon_action: Option<WireWeaponAction>,
    ) {
        self.sequence += 1;
        let active_weapon_archetype = weapon_action.map(|_| "shotgun".to_string());
        let record = if self.sequence == 1 {
            EntityRecord::FullBaseline {
                assist_facts: None,
                action_prompt: None,
                network_id: PAWN.0,
                baseline_id: 1,
                last_processed_client_tick: None,
                local_player,
                entity_class: None,
                active_weapon_archetype,
                npc_equipment: None,
                projectile_presentation: None,
                presentation_binding: None,
                rays_pass: false,
                takes_up_space: None,
                weapon_action,
                weapon_mode: 0,
                components,
            }
        } else {
            EntityRecord::Delta {
                assist_facts: None,
                action_prompt: None,
                network_id: PAWN.0,
                baseline_ref: self.sequence - 1,
                new_baseline_id: self.sequence,
                last_processed_client_tick: None,
                local_player,
                entity_class: None,
                active_weapon_archetype,
                npc_equipment: None,
                projectile_presentation: None,
                presentation_binding: None,
                rays_pass: false,
                takes_up_space: None,
                weapon_action,
                weapon_mode: 0,
                components,
            }
        };
        self.apply(server_tick, record);
    }

    fn apply(&mut self, server_tick: u32, record: EntityRecord) {
        let snapshot = SnapshotMessage {
            sequence: self.sequence,
            server_tick,
            records: vec![record],
            state_schema_fingerprint: [0; 32],
            state_records: Vec::new(),
            faction_sentiment_record: None,
            friendly_fire_record: None,
            ghost_audio: None,
            sky_controls: None,
            server_script_time: 0.0,
            level_tick: 0,
        };
        self.client.apply_snapshot(&mut self.registry, &snapshot);
    }

    /// The newest state heard of the pawn.
    fn heard(&self) -> Option<&PawnWeaponState> {
        self.client.pawn_weapons.0.get(&PAWN)?.timeline.newest()
    }
}

#[test]
fn only_a_record_with_movement_state_speaks_for_the_action() {
    let mut peer = Peer::new();
    assert_eq!(peer.heard(), None);
    let action = |peer: &Peer| peer.heard().unwrap().action;
    peer.receive(14, false, vec![transform(), movement()], Some(RELOAD));
    assert_eq!(action(&peer), Some(RELOAD), "from the baseline");

    peer.receive(16, false, vec![transform()], None);
    assert_eq!(action(&peer), Some(RELOAD), "nothing was said");

    peer.receive(18, false, vec![transform(), movement()], None);
    assert_eq!(action(&peer), None, "the delta ended it");
    assert_eq!(peer.heard().unwrap().stamp, 18);
}

#[test]
fn a_despawn_and_a_level_unload_forget_the_weapon() {
    for unload in [true, false] {
        let mut peer = Peer::new();
        peer.receive(14, false, vec![transform(), movement()], Some(RELOAD));
        assert!(peer.heard().is_some());
        if unload {
            peer.client.reset_for_level_unload();
        } else {
            peer.sequence += 1;
            peer.apply(
                16,
                EntityRecord::Despawn {
                    network_id: PAWN.0,
                    tombstone_id: 1,
                    reason: 0,
                },
            );
        }
        assert_eq!(peer.heard(), None, "unload: {unload}");
    }
}

const CLIENT: u64 = 7;

/// A host that tells one client of the pawn, a rifle in its hand at first. Each
/// snapshot is lost unless it is received, and each ack unless it is returned.
struct Told {
    server: ServerReplication,
    peer: Peer,
}

impl Told {
    fn new() -> Self {
        let mut server = ServerReplication::new();
        server.register_client(CLIENT);
        let mut told = Self {
            server,
            peer: Peer::new(),
        };
        told.pawn("rifle", None, WireGroundRef::World);
        told
    }

    fn pawn(&mut self, weapon: &str, action: Option<WireWeaponAction>, ground: WireGroundRef) {
        self.server.ingest_tick(vec![EntitySnapshot {
            active_weapon_archetype: Some(weapon.to_owned()),
            weapon_action: action,
            weapon_mode: 0,
            ..EntitySnapshot::unowned(PAWN.0, vec![transform(), movement_on(ground)])
        }]);
    }

    fn send(&mut self, server_tick: u32) -> SnapshotMessage {
        let raw = self.server.encode_for_client(CLIENT, server_tick).unwrap();
        crate::decode_snapshot(&wire::encode(&raw)).expect("a valid snapshot")
    }

    fn receive(&mut self, snapshot: &SnapshotMessage) -> ApplyOutcome {
        let Peer {
            registry, client, ..
        } = &mut self.peer;
        client.apply_snapshot(registry, snapshot)
    }

    fn acknowledge(&mut self, outcome: &ApplyOutcome) {
        let ack = outcome.ack.as_ref().expect("the snapshot was accepted");
        self.server.apply_ack(
            CLIENT,
            ack.latest_snapshot_sequence,
            &ack.entity_baselines,
            &ack.despawn_tombstones,
        );
    }

    /// One snapshot with its ack.
    fn exchange(&mut self, server_tick: u32) -> SnapshotMessage {
        let snapshot = self.send(server_tick);
        let outcome = self.receive(&snapshot);
        self.acknowledge(&outcome);
        snapshot
    }

    fn heard(&self) -> &PawnWeaponState {
        self.peer.heard().expect("the pawn was heard of")
    }

    fn fired(&self, tick: u32) -> Option<&str> {
        let pawn = &self.peer.client.pawn_weapons.0[&PAWN];
        pawn.timeline.weapon_that_fired(tick)
    }
}

fn action(kind: WireWeaponActionKind, start_tick: u32) -> Option<WireWeaponAction> {
    Some(WireWeaponAction {
        kind,
        start_tick,
        duration_ms: 500,
    })
}

// Regression: the only snapshot that told of an action was lost while the first
// baseline's ack was on its way, the next left the pawn out, and the action then read
// as one long under way: its first events never fired, and a draw came in late.
#[test]
fn a_change_lost_behind_an_unacked_baseline_is_still_news() {
    for (weapon, kind) in [
        ("rifle", WireWeaponActionKind::Reload),
        ("pistol", WireWeaponActionKind::Draw),
    ] {
        let mut told = Told::new();
        let first = told.send(101);
        let acked = told.receive(&first);
        told.pawn(weapon, action(kind, 103), WireGroundRef::World);
        let lost = told.send(103);
        assert_eq!(lost.records.len(), 1, "the change goes out once");
        let silent = told.send(105);
        assert!(silent.records.is_empty(), "and is not told of again");
        told.receive(&silent);
        told.acknowledge(&acked);
        let delta = told.exchange(107);
        assert!(matches!(delta.records[..], [EntityRecord::Delta { .. }]));

        let heard = told.heard();
        assert_eq!((heard.stamp, heard.tick), (107, 103), "{kind:?}");
        assert!(heard.begins_its_action(), "{kind:?}");
        assert_eq!(told.fired(102), Some("rifle"));
        assert_eq!(told.fired(103), Some(weapon));
    }
}

/// The host leaves out a pawn that stands still, however long. Once a delta has shown
/// that it leaves out nothing else, the pawn is known to be as last heard up to the
/// last snapshot.
#[test]
fn a_pawn_left_out_because_nothing_changed_is_known_up_to_the_last_snapshot() {
    for by_delta in [true, false] {
        let mut told = Told::new();
        told.exchange(101);
        if by_delta {
            told.pawn(
                "rifle",
                action(WireWeaponActionKind::Reload, 103),
                WireGroundRef::World,
            );
            told.exchange(103);
        }
        for stamp in (105..=501).step_by(2) {
            assert!(told.exchange(stamp).records.is_empty());
        }
        told.pawn("pistol", None, WireGroundRef::World);
        told.exchange(503);
        assert_eq!(told.fired(503), Some("pistol"));
        assert_eq!(told.fired(502), None, "either may have fired it");
        // Until a delta, a change may have been lost anywhere since the baseline.
        assert_eq!(told.fired(501), by_delta.then_some("rifle"));

        told.pawn(
            "pistol",
            action(WireWeaponActionKind::Reload, 505),
            WireGroundRef::World,
        );
        told.exchange(505);
        assert_eq!(told.heard().tick, 505);
        assert!(told.heard().begins_its_action());
    }
}

#[test]
fn an_action_begun_after_a_long_silence_is_news_on_its_own_start() {
    let mut told = Told::new();
    told.exchange(101);
    for stamp in (103..=501).step_by(2) {
        assert!(told.exchange(stamp).records.is_empty());
    }
    told.pawn(
        "rifle",
        action(WireWeaponActionKind::Reload, 502),
        WireGroundRef::World,
    );
    told.exchange(503);
    assert_eq!(told.heard().tick, 502);
    assert!(told.heard().begins_its_action());
}

/// A record this client refuses says nothing, though its snapshot is accepted.
#[test]
fn a_change_told_only_by_refused_records_is_still_news() {
    let mut told = Told::new();
    told.exchange(101);
    // A delta first, so that a snapshot without the pawn is taken at its word.
    told.pawn(
        "rifle",
        action(WireWeaponActionKind::Reload, 50),
        WireGroundRef::World,
    );
    told.exchange(103);
    let reload = action(WireWeaponActionKind::Reload, 105);
    // No such mover is loaded here.
    told.pawn("rifle", reload, WireGroundRef::Mover(99));
    for stamp in [105, 107] {
        let refused = told.send(stamp);
        assert_eq!(refused.records.len(), 1);
        let outcome = told.receive(&refused);
        assert!(outcome.ack.as_ref().unwrap().entity_baselines.is_empty());
        told.acknowledge(&outcome);
    }
    told.pawn("rifle", reload, WireGroundRef::World);
    told.exchange(109);
    let heard = told.heard();
    assert_eq!((heard.stamp, heard.tick), (109, 105));
    assert!(heard.begins_its_action());
}

/// Draw the pawn on a frame whose meters stand at `clock`, and read its tick.
fn draws_at(peer: &mut Peer, clock: Option<f64>) -> f64 {
    let (registry, client) = (&mut peer.registry, &mut peer.client);
    client.present_pawn_weapons(
        clock,
        registry,
        &[],
        &Default::default(),
        &Default::default(),
    );
    let own = client.presented_own_weapon().expect("it is drawn");
    assert!(own.own);
    own.timeline.tick()
}

/// The clock counts completed ticks, one behind the stamp of the state they left.
#[test]
fn the_own_pawn_is_drawn_on_the_meters_clock() {
    let mut peer = Peer::new();
    peer.receive(14, true, vec![transform(), movement()], Some(RELOAD));
    assert_eq!(draws_at(&mut peer, None), 14.0, "its newest news");
    assert_eq!(draws_at(&mut peer, Some(13.5)), 14.5);
    let progress = |peer: &Peer| {
        let own = peer.client.presented_own_weapon().unwrap();
        own.timeline.reload().map(|reload| reload.progress)
    };
    // 2.5 ticks past the start of 30.
    assert!((progress(&peer).unwrap() - 2.5 / 30.0).abs() < 1.0e-3);

    peer.receive(16, true, vec![transform(), movement()], Some(RELOAD));
    assert_eq!(draws_at(&mut peer, Some(12.0)), 14.5, "it never rewinds");
    // In an outage it holds where the meters do.
    let held = 16.0 + HOLD_CAP_TICKS;
    assert_eq!(draws_at(&mut peer, Some(90.0)), held);
    let then = progress(&peer);
    assert!(then.is_some_and(|progress| progress < 1.0), "{then:?}");
    assert_eq!(draws_at(&mut peer, Some(95.0)), held);
    assert_eq!(progress(&peer), then);
}
