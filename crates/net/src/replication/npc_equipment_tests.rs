// Equipment identity changes use the ordinary baseline delivery/repair contract.
// See: context/lib/networking.md
use super::*;
use crate::wire::{RECORD_KIND_DELTA, WireNpcEquipment};

fn npc(items: Option<WireNpcEquipment>) -> EntitySnapshot {
    let mut entity = entity(7, vec![transform(0.0)]);
    entity.entity_class = Some("descriptor:grunt".into());
    entity.npc_equipment = items;
    entity
}
fn kit(hand: &str) -> WireNpcEquipment {
    WireNpcEquipment {
        wielded_weapon: hand.into(),
        carried_weapons: vec!["pistol".into(), "rifle".into()],
        worn_gear: vec!["visor".into()],
    }
}

#[test]
fn npc_equipment_dirties_fixed_pose_resends_latest_after_loss_and_seeds_late_join() {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    server.ingest_tick(vec![npc(Some(kit("rifle")))]);
    let first = server.encode_for_client(CLIENT_A, 0).unwrap();
    let original = server.current_baseline_id(7).unwrap();
    server.apply_ack(CLIENT_A, first.sequence, &[(7, original)], &[]);
    server.ingest_tick(vec![npc(Some(kit("pistol")))]);
    let changed = server.current_baseline_id(7).unwrap();
    assert_ne!(original, changed);
    let lost = server.encode_for_client(CLIENT_A, 2).unwrap();
    assert_eq!(lost.records[0].record_kind, RECORD_KIND_DELTA);
    assert_eq!(lost.records[0].npc_equipment, kit("pistol"));
    // No intermediate capture is needed: later tick/frame capture retains current identities.
    server.ingest_tick(vec![npc(Some(kit("pistol")))]);
    assert_eq!(server.current_baseline_id(7), Some(changed));
    let received = server.encode_for_client(CLIENT_A, 6).unwrap();
    assert_eq!(received.records[0].npc_equipment, kit("pistol"));
    server.register_client(CLIENT_B);
    let joined = server.encode_for_client(CLIENT_B, 8).unwrap();
    assert!(joined.records[0].has_npc_equipment);
    assert_eq!(joined.records[0].npc_equipment, kit("pistol"));
    server.apply_ack(CLIENT_A, received.sequence, &[(7, changed)], &[]);
    assert!(
        server
            .encode_for_client(CLIENT_A, 10)
            .unwrap()
            .records
            .is_empty()
    );
    server.ingest_tick(vec![npc(Some(WireNpcEquipment::default()))]);
    let empty = server.encode_for_client(CLIENT_A, 12).unwrap();
    assert!(empty.records[0].has_npc_equipment);
    assert_eq!(empty.records[0].npc_equipment, WireNpcEquipment::default());
    let empty_id = server.current_baseline_id(7).unwrap();
    server.ingest_tick(vec![npc(None)]);
    assert_ne!(server.current_baseline_id(7), Some(empty_id));
    let absent = server.encode_for_client(CLIENT_A, 14).unwrap();
    assert!(!absent.records[0].has_npc_equipment);
    assert!(absent.validate().is_ok());
}

#[test]
fn encoder_drops_npc_equipment_from_a_record_without_entity_class() {
    let mut server = ServerReplication::new();
    server.register_client(CLIENT_A);
    let mut classless = entity(7, vec![transform(0.0)]);
    classless.npc_equipment = Some(kit("rifle"));
    server.ingest_tick(vec![classless]);
    let record = &server.encode_for_client(CLIENT_A, 0).unwrap().records[0];
    assert!(!record.has_entity_class);
    assert!(!record.has_npc_equipment);
    assert_eq!(record.npc_equipment, WireNpcEquipment::default());
}
