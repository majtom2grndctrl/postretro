// Friendly-fire overlay sync: host lowering to the snapshot record and client apply.
// See: context/lib/networking.md §Admission and content parity

use std::cell::RefCell;

use postretro_entities::{
    FactionRegistry, FriendlyFireDispatch, FriendlyFireRow, FriendlyFireRowDescriptor,
    FriendlyFireShots, FriendlyFireState, MAX_FRIENDLY_FIRE_DISPATCH_TYPES,
    MAX_FRIENDLY_FIRE_OVERRIDES,
};
use postretro_foundation::defense::DefenseVocabulary;
use postretro_net::state_slots::{
    FRIENDLY_FIRE_DISPATCH_ALL, FRIENDLY_FIRE_DISPATCH_NONE, FRIENDLY_FIRE_DISPATCH_TYPES,
    FRIENDLY_FIRE_RECORD_KIND_DELTA, FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE,
    FRIENDLY_FIRE_SHOTS_DERIVED, FRIENDLY_FIRE_SHOTS_PASS, FRIENDLY_FIRE_SHOTS_STOP,
    FriendlyFireWireRow, MAX_FRIENDLY_FIRE_ROW_DISPATCH_TYPES, MAX_FRIENDLY_FIRE_ROWS,
    RawFriendlyFireRecord,
};

use super::sparse_overlay::{SparseOverlayReplication, accept_overlay_record};
use super::{ClientStateApply, HostStateReplication};

pub(super) type FriendlyFireReplication = SparseOverlayReplication<FriendlyFireWireRow>;

impl HostStateReplication {
    /// Lower the host's live friendly-fire overlay once per snapshot frame,
    /// resolving `dispatch` type names to `defense` indices. Unchanged frames
    /// reuse the last lowering.
    pub(crate) fn ingest_friendly_fire(
        &mut self,
        friendly_fire: &FriendlyFireState,
        defense: &DefenseVocabulary,
    ) {
        if let Err(error) = self
            .friendly_fire
            .ingest_lowered(friendly_fire.generation(), || {
                lower_rows(friendly_fire, defense)
            })
        {
            // Keep the last encodable complete set rather than send a partial one.
            log::warn!("[Net] retaining last friendly-fire replication set: {error}");
        }
    }

    /// This recipient's complete friendly-fire record, or `None` when it
    /// already holds the host's set.
    pub(crate) fn produce_friendly_fire_for_client(
        &self,
        client_id: u64,
    ) -> Option<RawFriendlyFireRecord> {
        let record = self.friendly_fire.record_for_client(client_id)?;
        Some(RawFriendlyFireRecord {
            kind: if record.baseline_ref.is_some() {
                FRIENDLY_FIRE_RECORD_KIND_DELTA
            } else {
                FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE
            },
            has_baseline_ref: record.baseline_ref.is_some(),
            baseline_ref: record.baseline_ref.unwrap_or(0),
            baseline_id: record.baseline_id,
            rows: record.entries.to_vec(),
        })
    }
}

fn lower_rows(
    friendly_fire: &FriendlyFireState,
    defense: &DefenseVocabulary,
) -> Result<Vec<FriendlyFireWireRow>, String> {
    debug_assert_eq!(MAX_FRIENDLY_FIRE_OVERRIDES, MAX_FRIENDLY_FIRE_ROWS);
    debug_assert_eq!(
        MAX_FRIENDLY_FIRE_DISPATCH_TYPES,
        MAX_FRIENDLY_FIRE_ROW_DISPATCH_TYPES
    );
    let index = |index: usize| {
        u16::try_from(index)
            .map_err(|_| format!("faction index {index} cannot fit the u16 wire representation"))
    };
    friendly_fire
        .iter()
        .map(|(from, to, row)| {
            let (dispatch, dispatch_types) = match row.dispatch() {
                FriendlyFireDispatch::None => (FRIENDLY_FIRE_DISPATCH_NONE, Vec::new()),
                FriendlyFireDispatch::All => (FRIENDLY_FIRE_DISPATCH_ALL, Vec::new()),
                FriendlyFireDispatch::Types(names) => {
                    let mut types = names
                        .iter()
                        .map(|name| {
                            defense
                                .type_index(name)
                                .and_then(|index| u16::try_from(index).ok())
                                .ok_or_else(|| {
                                    format!("damage type `{name}` has no u16 vocabulary index")
                                })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    types.sort_unstable();
                    (FRIENDLY_FIRE_DISPATCH_TYPES, types)
                }
            };
            Ok(FriendlyFireWireRow {
                from_idx: index(from)?,
                to_idx: index(to)?,
                damage: row.damage(),
                knockback: row.knockback(),
                dispatch,
                dispatch_types,
                shots: match row.shots() {
                    FriendlyFireShots::Pass => FRIENDLY_FIRE_SHOTS_PASS,
                    FriendlyFireShots::Stop => FRIENDLY_FIRE_SHOTS_STOP,
                    FriendlyFireShots::Derived => FRIENDLY_FIRE_SHOTS_DERIVED,
                },
            })
        })
        .collect()
}

impl ClientStateApply {
    /// Validate and atomically replace the client's friendly-fire overlay
    /// from one host record. Indices resolve against this client's faction
    /// registry and damage vocabulary, which the digest keeps equal to the
    /// host's. Nothing touches the live overlay until every row resolves.
    pub(crate) fn apply_friendly_fire(
        &mut self,
        factions: &FactionRegistry,
        defense: &DefenseVocabulary,
        friendly_fire: &RefCell<FriendlyFireState>,
        record: Option<&RawFriendlyFireRecord>,
    ) -> Option<u32> {
        let typed = match record?.validate() {
            Ok(record) => record,
            Err(error) => {
                log::warn!(
                    "[Net] dropping malformed friendly-fire record; keeping existing overlay: {error}"
                );
                return None;
            }
        };
        let baseline_id = accept_overlay_record(
            self.held_friendly_fire_baseline,
            typed.is_full_baseline(),
            typed.baseline_id(),
            "friendly-fire",
        )?;

        let mut replacement = FriendlyFireState::default();
        for wire in typed.rows() {
            let (from, to) = (wire.from_idx, wire.to_idx);
            if let Err(error) = apply_row(factions, defense, &mut replacement, wire) {
                log::warn!(
                    "[Net] friendly-fire record row ({from}, {to}) {error}; keeping existing overlay"
                );
                return None;
            }
        }
        *friendly_fire.borrow_mut() = replacement;
        self.held_friendly_fire_baseline = Some(baseline_id);
        Some(baseline_id)
    }
}

fn apply_row(
    factions: &FactionRegistry,
    defense: &DefenseVocabulary,
    replacement: &mut FriendlyFireState,
    wire: &FriendlyFireWireRow,
) -> Result<(), String> {
    for index in [wire.from_idx, wire.to_idx] {
        if factions.resolved_name(usize::from(index)).is_none() {
            return Err(format!("names unknown faction index {index}"));
        }
    }
    let dispatch = match wire.dispatch {
        FRIENDLY_FIRE_DISPATCH_NONE => FriendlyFireDispatch::None,
        FRIENDLY_FIRE_DISPATCH_ALL => FriendlyFireDispatch::All,
        _ => FriendlyFireDispatch::Types(
            wire.dispatch_types
                .iter()
                .map(|&index| {
                    defense
                        .damage_types
                        .get(usize::from(index))
                        .map(|declaration| declaration.name.clone())
                        .ok_or_else(|| format!("names unknown damage type index {index}"))
                })
                .collect::<Result<_, _>>()?,
        ),
    };
    let shots = match wire.shots {
        FRIENDLY_FIRE_SHOTS_PASS => FriendlyFireShots::Pass,
        FRIENDLY_FIRE_SHOTS_STOP => FriendlyFireShots::Stop,
        _ => FriendlyFireShots::Derived,
    };
    let row = FriendlyFireRow::from_descriptor(&FriendlyFireRowDescriptor {
        damage: wire.damage,
        knockback: Some(wire.knockback),
        dispatch: Some(dispatch),
        shots: Some(shots),
    })?;
    let (from, to) = (f32::from(wire.from_idx), f32::from(wire.to_idx));
    let baseline = factions.friendly_fire_row(from, to);
    if row == *baseline {
        return Err("carried its table row".to_string());
    }
    replacement
        .set(from, to, row, baseline)
        .map(drop)
        .map_err(|error| format!("violates the live overlay invariant: {error}"))
}
