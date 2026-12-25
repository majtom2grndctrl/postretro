// Current NPC item identities, independent of registry and descriptor lookup.
// See: context/lib/networking.md §Snapshot apply ordering.

use super::{RawEntityRecord, ValidationError};
use bitcode::{Decode, Encode};

/// Current canonical identities. Names are opaque; each peer resolves its own models.
/// Lists use strictly ascending UTF-8 byte order. Empty wielded means no hand item.
#[derive(Debug, Clone, Default, PartialEq, Eq, Encode, Decode)]
pub struct WireNpcEquipment {
    pub wielded_weapon: String,
    pub carried_weapons: Vec<String>,
    pub worn_gear: Vec<String>,
}

impl RawEntityRecord {
    pub(super) fn carries_npc_equipment_fields(&self) -> bool {
        self.has_npc_equipment || self.npc_equipment != WireNpcEquipment::default()
    }

    pub(super) fn validate_npc_equipment(
        &self,
    ) -> Result<Option<WireNpcEquipment>, ValidationError> {
        if !self.has_npc_equipment {
            return if self.carries_npc_equipment_fields() {
                Err(ValidationError::InvalidNpcEquipmentMetadata)
            } else {
                Ok(None)
            };
        }
        let equipment = &self.npc_equipment;
        let sorted_unique = |names: &[String]| {
            names
                .windows(2)
                .all(|pair| pair[0].as_bytes() < pair[1].as_bytes())
        };
        if !sorted_unique(&equipment.carried_weapons)
            || !sorted_unique(&equipment.worn_gear)
            || (!equipment.wielded_weapon.is_empty()
                && !equipment
                    .carried_weapons
                    .contains(&equipment.wielded_weapon))
        {
            return Err(ValidationError::InvalidNpcEquipmentMetadata);
        }
        // Class legality belongs to netcode; this crate never resolves entity classes.
        Ok(Some(equipment.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replication::{EntitySnapshot, ServerReplication};
    use crate::wire::{
        ComponentPayload, EntityRecord, RECORD_KIND_DELTA, RECORD_KIND_DESPAWN, RawSnapshotMessage,
        WireTransform, decode, encode,
    };

    fn raw() -> RawEntityRecord {
        let mut server = ServerReplication::new();
        server.register_client(1);
        let mut entity = EntitySnapshot::unowned(
            7,
            vec![ComponentPayload::Transform(WireTransform {
                position: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            })],
        );
        entity.entity_class = Some("descriptor:grunt".into());
        server.ingest_tick(vec![entity]);
        server.encode_for_client(1, 0).unwrap().records.remove(0)
    }

    #[test]
    fn npc_equipment_codec_distinguishes_absent_empty_and_unicode_identities() {
        for equipment in [
            None,
            Some(WireNpcEquipment::default()),
            Some(WireNpcEquipment {
                wielded_weapon: "éclair".into(),
                carried_weapons: vec!["zeta".into(), "éclair".into(), "火".into()],
                worn_gear: vec!["visor".into(), "防具".into()],
            }),
        ] {
            for kind in [crate::wire::RECORD_KIND_FULL_BASELINE, RECORD_KIND_DELTA] {
                let mut record = raw();
                record.record_kind = kind;
                record.has_npc_equipment = equipment.is_some();
                record.npc_equipment = equipment.clone().unwrap_or_default();
                let decoded: RawEntityRecord = decode(&encode(&record)).unwrap();
                let received = match decoded.validate().unwrap() {
                    EntityRecord::FullBaseline { npc_equipment, .. }
                    | EntityRecord::Delta { npc_equipment, .. } => npc_equipment,
                    EntityRecord::Despawn { .. } => panic!("live record"),
                };
                assert_eq!(received, equipment);
            }
        }
    }

    #[test]
    fn npc_equipment_rejects_unflagged_names_unordered_duplicates_and_missing_hand() {
        let invalid = [
            WireNpcEquipment {
                wielded_weapon: "rifle".into(),
                ..Default::default()
            },
            WireNpcEquipment {
                carried_weapons: vec!["rifle".into()],
                ..Default::default()
            },
            WireNpcEquipment {
                worn_gear: vec!["visor".into()],
                ..Default::default()
            },
        ];
        for equipment in invalid {
            let mut record = raw();
            record.npc_equipment = equipment;
            assert_eq!(
                record.validate(),
                Err(ValidationError::InvalidNpcEquipmentMetadata)
            );
        }
        for (weapons, gear) in [
            (vec!["z", "a"], vec![]),
            (vec!["a", "a"], vec![]),
            (vec![], vec!["火", "é"]),
            (vec![], vec!["a", "a"]),
        ] {
            let mut record = raw();
            record.has_npc_equipment = true;
            record.npc_equipment.carried_weapons = weapons.into_iter().map(String::from).collect();
            record.npc_equipment.worn_gear = gear.into_iter().map(String::from).collect();
            assert_eq!(
                record.validate(),
                Err(ValidationError::InvalidNpcEquipmentMetadata)
            );
        }
        let mut record = raw();
        record.has_npc_equipment = true;
        record.npc_equipment.wielded_weapon = "rifle".into();
        assert_eq!(
            record.validate(),
            Err(ValidationError::InvalidNpcEquipmentMetadata)
        );
    }

    #[test]
    fn npc_equipment_tombstones_reject_flag_or_each_payload_even_when_unflagged() {
        for variation in 0..4 {
            let mut record = raw();
            record.record_kind = RECORD_KIND_DESPAWN;
            record.components.clear();
            record.has_entity_class = false;
            record.entity_class.clear();
            match variation {
                0 => record.has_npc_equipment = true,
                1 => record.npc_equipment.wielded_weapon = "rifle".into(),
                2 => record.npc_equipment.carried_weapons.push("rifle".into()),
                _ => record.npc_equipment.worn_gear.push("visor".into()),
            }
            assert_eq!(record.validate(), Err(ValidationError::MetadataOnDespawn));
        }
    }

    #[test]
    fn npc_equipment_version_gate_refuses_previous_snapshot_epoch() {
        const { assert!(crate::handshake::WIRE_VERSION > 47) };
        let mut server = ServerReplication::new();
        server.register_client(1);
        let mut snapshot = server.encode_for_client(1, 0).unwrap();
        snapshot.version = 29;
        let decoded: RawSnapshotMessage = decode(&encode(&snapshot)).unwrap();
        assert_eq!(
            decoded.validate(),
            Err(ValidationError::VersionMismatch {
                expected: crate::wire::SNAPSHOT_VERSION,
                received: 29
            })
        );
    }
}
