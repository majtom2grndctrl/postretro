// Current carried identities cross the actual host capture/codec/client presentation seams.
// See: context/lib/networking.md §Snapshot apply ordering, §Weapon placement is content
use super::tests::{
    BACKPACK, EXO_RIG, GRIP_TAPE, PISTOL_EXO, PISTOL_TROOPER, RIFLE_EXO, RIFLE_TROOPER, SLING,
    TRIMMER, TROOPER_RIG, UNLOADED, character, entry, mounted, pairs, store, weapon_entity,
};
use super::*;
use crate::replication::{ReplicableSet, produce_owned_snapshots};
use crate::scripting::builtins::data_archetype::apply_data_archetype_dispatch;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, placement,
};
use postretro_entities::ComponentKind;
use postretro_net::replication::ServerReplication;
use postretro_net::wire::{self, RawSnapshotMessage};
use postretro_test_log_capture::LogCapture;

fn descriptors() -> Vec<EntityTypeDescriptor> {
    let mut result = Vec::new();
    // Every weapon, holster and gear model is rig-local, so a client composing
    // from the wrong archetype's table draws a different model.
    for (name, rig, rifle, pistol, holster, visor) in [
        ("grunt", EXO_RIG, RIFLE_EXO, PISTOL_EXO, SLING, BACKPACK),
        (
            "trooper",
            TROOPER_RIG,
            RIFLE_TROOPER,
            PISTOL_TROOPER,
            GRIP_TAPE,
            TRIMMER,
        ),
    ] {
        let mut rifle_entry = entry("rifle", &[("hand_r", rifle)]);
        rifle_entry.holstered = Some([("back".into(), holster.into())].into());
        let mut npc = character(
            name,
            rig,
            &[("hand_r", GRIP_TAPE)],
            Some(vec![
                rifle_entry,
                entry("pistol", &[("hand_r", pistol)]),
                entry("visor", &[("back", visor)]),
            ]),
        );
        npc.movement = None;
        npc.inventory = None;
        npc.behavior = behavior_enemy_descriptor(name).behavior;
        npc.behavior
            .as_mut()
            .unwrap()
            .attacks
            .get_mut("claw")
            .unwrap()
            .weapon = Some("rifle".into());
        npc.equipment=Some(serde_json::from_value(serde_json::json!([{"set":{"name":"kit","weapons":["rifle","pistol"],"wield":"pistol","gear":["visor"]}}])).unwrap());
        result.push(npc);
    }
    result.push(weapon_entity("rifle"));
    result.push(weapon_entity("pistol"));
    result
}
struct Session {
    descriptors: Vec<EntityTypeDescriptor>,
    host: EntityRegistry,
    client: EntityRegistry,
    replicable: ReplicableSet,
    allocator: crate::NetworkIdAllocator,
    server: ServerReplication,
    replication: ClientReplication,
    store: HitZoneStore,
    tables: crate::scripting_systems::mesh_anim::MeshClipTables,
    /// The client whose stream `packet` encodes and whose acks `receive` applies.
    recipient: u64,
}
impl Session {
    fn new() -> Self {
        let mut server = ServerReplication::new();
        server.register_client(1);
        Self {
            descriptors: descriptors(),
            host: EntityRegistry::new(),
            client: EntityRegistry::new(),
            replicable: ReplicableSet::new(),
            allocator: crate::NetworkIdAllocator::new(),
            server,
            replication: ClientReplication::new(),
            store: store(),
            tables: Default::default(),
            recipient: 1,
        }
    }
    /// A fresh client joins; later packets and acks belong to its stream.
    fn join(&mut self, client: u64) {
        self.server.register_client(client);
        self.recipient = client;
    }
    fn spawn(&mut self, class: &str) -> EntityId {
        self.spawn_with(class, &[])
    }
    fn spawn_with(&mut self, class: &str, kvps: &[(&str, &str)]) -> EntityId {
        let before: std::collections::HashSet<_> = self
            .host
            .iter_with_kind(ComponentKind::Brain)
            .map(|(id, _)| id)
            .collect();
        apply_data_archetype_dispatch(
            &[placement(class, kvps)],
            &self.descriptors,
            &std::collections::HashSet::new(),
            &mut self.host,
            None,
        );
        let id = self
            .host
            .iter_with_kind(ComponentKind::Brain)
            .find(|(id, _)| !before.contains(id))
            .unwrap()
            .0;
        self.replicable.register(id);
        id
    }
    fn change(&mut self, id: EntityId, hand: Option<&str>, weapons: &[&str], gear: &[&str]) {
        let mut items = self.host.npc_equipment(id).unwrap().items().clone();
        items.wielded_weapon = hand.map(str::to_owned);
        items.carried_weapons = weapons.iter().map(|s| s.to_string()).collect();
        items.worn_gear = gear.iter().map(|s| s.to_string()).collect();
        self.host.replace_npc_equipment_items(id, items);
    }
    fn packet(&mut self, tick: u32) -> RawSnapshotMessage {
        let owned = produce_owned_snapshots(
            &self.host,
            &self.replicable,
            &mut self.allocator,
            &crate::MovementOwners::new(),
            &crate::HostCommandQueues::new(),
        );
        self.server.ingest_tick(owned);
        self.server.encode_for_client(self.recipient, tick).unwrap()
    }
    fn receive_with(
        &mut self,
        raw: &RawSnapshotMessage,
        descriptors: &[EntityTypeDescriptor],
    ) -> crate::client::ApplyOutcome {
        let snapshot = crate::decode_snapshot(&wire::encode(raw)).unwrap();
        let outcome = self.replication.apply_snapshot(&mut self.client, &snapshot);
        crate::snapshot_apply::materialize_remote_entities(
            &outcome.remote_entities,
            descriptors,
            &mut self.client,
            &mut self.replication,
            raw.server_tick,
            None,
            &self.store,
            &self.tables,
        );
        // No render clock here: a queued equipment change draws on arrival.
        crate::snapshot_apply::present_due_npc_equipment(
            &mut self.client,
            &mut self.replication,
            descriptors,
            &self.store,
            &self.tables,
        );
        if let Some(ack) = &outcome.ack {
            self.server.apply_ack(
                self.recipient,
                ack.latest_snapshot_sequence,
                &ack.entity_baselines,
                &ack.despawn_tombstones,
            );
        }
        outcome
    }
    fn receive(&mut self, raw: &RawSnapshotMessage) -> crate::client::ApplyOutcome {
        self.receive_with(raw, &self.descriptors.clone())
    }
    /// Sample remotes at `render_tick`, which names the render clock, then
    /// redraw the equipment changes it reached, as a client frame does.
    fn present_at(&mut self, render_tick: f64) {
        self.replication
            .sample_into_registry(&mut self.client, render_tick, 0.0, 1.0);
        crate::client_present_due_npc_equipment(
            &mut self.client,
            &mut self.replication,
            &self.descriptors,
            &self.store,
            &self.tables,
        );
    }
    fn copy(&mut self, id: EntityId) -> EntityId {
        let nid = self.allocator.stamp(id);
        self.replication.map()[&nid]
    }
    fn mounts(&mut self, id: EntityId) -> Vec<(String, String)> {
        let copy = self.copy(id);
        mounted(&self.client, copy)
    }
}

#[test]
fn npc_equipment_host_capture_materializes_each_rigs_models_and_updates_current_items() {
    let mut s = Session::new();
    let a = s.spawn("grunt");
    let b = s.spawn("trooper");
    let packet = s.packet(0);
    assert!(packet.records.iter().all(|r| r.has_npc_equipment));
    s.receive(&packet);
    assert_eq!(
        s.mounts(a),
        pairs(&[("back", BACKPACK), ("hand_r", PISTOL_EXO)])
    );
    assert_eq!(
        s.mounts(b),
        pairs(&[("back", TRIMMER), ("hand_r", PISTOL_TROOPER)])
    );
    s.change(a, Some("rifle"), &["rifle", "pistol"], &[]);
    let packet = s.packet(2);
    s.receive(&packet);
    assert_eq!(s.mounts(a), pairs(&[("hand_r", RIFLE_EXO)]));
    s.change(a, Some("pistol"), &["rifle", "pistol"], &[]);
    let packet = s.packet(4);
    s.receive(&packet);
    assert_eq!(
        s.mounts(a),
        pairs(&[("back", SLING), ("hand_r", PISTOL_EXO)])
    );
    s.change(b, Some("pistol"), &["rifle", "pistol"], &[]);
    let packet = s.packet(6);
    s.receive(&packet);
    assert_eq!(
        s.mounts(b),
        pairs(&[("back", GRIP_TAPE), ("hand_r", PISTOL_TROOPER)])
    );
    for id in [a, b] {
        let copy = s.copy(id);
        for kind in [
            ComponentKind::Inventory,
            ComponentKind::Brain,
            ComponentKind::Agent,
            ComponentKind::Weapon,
        ] {
            assert!(!s.client.has_component_kind(copy, kind).unwrap());
        }
    }
}

#[test]
fn npc_equipment_capture_reads_latest_state_after_lost_update_and_late_join() {
    let mut s = Session::new();
    let id = s.spawn("grunt");
    let before = s.packet(0);
    s.receive(&before);
    assert_eq!(before.records[0].npc_equipment.wielded_weapon, "pistol");
    // The change lands between snapshots; the packet stamped 4 is lost and the
    // one stamped 8 must still carry it.
    s.change(id, Some("rifle"), &["rifle"], &[]);
    let lost = s.packet(4);
    assert_eq!(lost.records[0].npc_equipment.wielded_weapon, "rifle");
    let later = s.packet(8);
    assert_eq!(later.records[0].npc_equipment.wielded_weapon, "rifle");
    s.receive(&later);
    assert_eq!(s.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
    s.replication.reset_for_level_unload();
    s.client = EntityRegistry::new();
    s.join(2);
    let join = s.packet(10);
    s.receive(&join);
    assert_eq!(s.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
}

#[test]
fn npc_equipment_empty_and_absent_are_distinct_with_stale_local_equipment_descriptor() {
    let mut s = Session::new();
    let id = s.spawn("grunt");
    s.change(id, None, &[], &[]);
    let empty = s.packet(0);
    s.receive(&empty);
    assert_eq!(s.mounts(id), pairs(&[("hand_r", GRIP_TAPE)]));
    s.host.set_npc_equipment_declared(id, false);
    let absent = s.packet(2);
    assert!(!absent.records[0].has_npc_equipment);
    s.receive(&absent);
    assert_eq!(s.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
    s.host.set_npc_equipment_declared(id, true);
    let empty = s.packet(4);
    assert!(empty.records[0].has_npc_equipment);
    s.receive(&empty);
    assert_eq!(s.mounts(id), pairs(&[("hand_r", GRIP_TAPE)]));
}

#[test]
fn npc_equipment_cached_identity_recovers_after_missing_descriptor_and_relevance_reentry() {
    let mut s = Session::new();
    let id = s.spawn("grunt");
    let first = s.packet(0);
    s.receive_with(&first, &[]);
    let copy = s.copy(id);
    assert!(
        !s.client
            .has_component_kind(copy, ComponentKind::Mesh)
            .unwrap()
    );
    // A normal later changed record retries the missing body using current cached identities.
    s.host
        .set_component(
            id,
            postretro_entities::Transform {
                position: glam::Vec3::X,
                ..Default::default()
            },
        )
        .unwrap();
    let retry = s.packet(2);
    s.receive(&retry);
    assert_eq!(
        s.mounts(id),
        pairs(&[("back", BACKPACK), ("hand_r", PISTOL_EXO)])
    );
    s.replicable.unregister(id);
    let leave = s.packet(4);
    s.receive(&leave);
    s.change(id, Some("rifle"), &["rifle"], &[]);
    s.replicable.register(id);
    let reenter = s.packet(6);
    s.receive(&reenter);
    assert_eq!(s.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
}

#[test]
fn npc_equipment_missing_client_entries_and_models_warn_once_and_skip() {
    let mut s = Session::new();
    let id = s.spawn("grunt");
    s.descriptors[0]
        .mesh
        .as_mut()
        .unwrap()
        .mounts
        .as_mut()
        .unwrap()
        .push(entry("missing", &[("back", UNLOADED)]));
    s.change(
        id,
        Some("pistol"),
        &["rifle", "pistol"],
        &["missing", "no-entry"],
    );
    let capture = LogCapture::start();
    for tick in [0, 2] {
        if tick == 2 {
            s.change(
                id,
                Some("rifle"),
                &["rifle", "pistol"],
                &["missing", "no-entry"],
            );
        }
        let raw = s.packet(tick);
        s.receive(&raw);
    }
    assert!(s.mounts(id).iter().all(|(_, model)| model != UNLOADED));
    let records = capture.records();
    assert_eq!(
        records
            .iter()
            .filter(|r| r.level == log::Level::Warn && r.message.contains(UNLOADED))
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| r.level == log::Level::Warn && r.message.contains("no-entry"))
            .count(),
        1
    );
}

// A hand swap draws when the render tick reaches the tick of the snapshot
// carrying it, on the clip's timeline, never on receipt (index.md "Replication
// carries…"; networking.md §Time sync, Enemy animation).
#[test]
fn npc_equipment_swap_received_ahead_of_the_render_tick_draws_when_the_render_tick_reaches_it() {
    let mut s = Session::new();
    let id = s.spawn("grunt");
    let spawn = s.packet(0);
    s.receive(&spawn);
    s.present_at(0.0);
    let kit = pairs(&[("back", BACKPACK), ("hand_r", PISTOL_EXO)]);
    assert_eq!(s.mounts(id), kit);
    s.change(id, Some("rifle"), &["rifle", "pistol"], &[]);
    let swap = s.packet(10);
    s.receive(&swap);
    assert_eq!(s.mounts(id), kit, "not on receipt");
    s.present_at(9.5);
    assert_eq!(s.mounts(id), kit, "the render tick trails the swap");
    s.present_at(10.0);
    assert_eq!(s.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
}

// A peer that materializes an NPC draws its current lists at once, though its
// render tick trails the snapshot that carried them.
#[test]
fn npc_equipment_materialize_draws_the_current_lists_at_once_while_the_render_tick_trails() {
    let mut s = Session::new();
    let first = s.spawn("grunt");
    let spawn = s.packet(0);
    s.receive(&spawn);
    s.present_at(5.0);
    let late = s.spawn("grunt");
    s.change(late, Some("rifle"), &["rifle", "pistol"], &[]);
    let arrival = s.packet(10);
    s.receive(&arrival);
    assert_eq!(s.mounts(late), pairs(&[("hand_r", RIFLE_EXO)]));
    assert_eq!(
        s.mounts(first),
        pairs(&[("back", BACKPACK), ("hand_r", PISTOL_EXO)])
    );
    s.present_at(10.0);
    assert_eq!(s.mounts(late), pairs(&[("hand_r", RIFLE_EXO)]));
}

// An equip and a later swap, both received before the render tick reaches
// either, draw in snapshot order, each on its own tick.
#[test]
fn npc_equipment_equip_then_swap_queued_ahead_of_the_render_tick_draw_in_order() {
    let mut s = Session::new();
    let id = s.spawn("grunt");
    let spawn = s.packet(0);
    s.receive(&spawn);
    s.present_at(0.0);
    let kit = pairs(&[("back", BACKPACK), ("hand_r", PISTOL_EXO)]);
    s.change(id, Some("pistol"), &["rifle", "pistol"], &[]);
    let equip = s.packet(10);
    s.receive(&equip);
    s.change(id, Some("rifle"), &["rifle", "pistol"], &[]);
    let swap = s.packet(20);
    s.receive(&swap);
    assert_eq!(s.mounts(id), kit, "neither draws on receipt");
    s.present_at(10.0);
    assert_eq!(
        s.mounts(id),
        pairs(&[("back", SLING), ("hand_r", PISTOL_EXO)]),
        "the equip first"
    );
    s.present_at(19.0);
    assert_eq!(
        s.mounts(id),
        pairs(&[("back", SLING), ("hand_r", PISTOL_EXO)])
    );
    s.present_at(20.0);
    assert_eq!(
        s.mounts(id),
        pairs(&[("hand_r", RIFLE_EXO)]),
        "then the swap"
    );
}

#[path = "npc_equipment_lifecycle_tests.rs"]
mod lifecycle;
