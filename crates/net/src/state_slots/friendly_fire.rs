// Friendly-fire sparse sync record: the host's live friendly-fire overlay on the snapshot.
// See: context/lib/networking.md §Admission and content parity

use bitcode::{Decode, Encode};

/// `kind` discriminant for a complete friendly-fire overlay a client holds no
/// baseline for.
pub const FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE: u16 = 0;
/// `kind` discriminant for a complete overlay against the client's held
/// baseline. Still the whole sparse set, so an absent row clears it.
pub const FRIENDLY_FIRE_RECORD_KIND_DELTA: u16 = 1;

/// Most rows one record carries; the engine's live overlay holds no more.
pub const MAX_FRIENDLY_FIRE_ROWS: usize = 4096;
/// Most damage types one row's `dispatch` list carries.
pub const MAX_FRIENDLY_FIRE_ROW_DISPATCH_TYPES: usize = 256;
/// Longest damage-type name a `dispatch` list carries, in UTF-8 bytes. Mirrors
/// the engine's damage-type name bound; netcode asserts the two agree.
pub const MAX_FRIENDLY_FIRE_DISPATCH_TYPE_NAME_BYTES: usize = 64;

pub const FRIENDLY_FIRE_DISPATCH_NONE: u8 = 0;
pub const FRIENDLY_FIRE_DISPATCH_ALL: u8 = 1;
/// Only the types in [`FriendlyFireWireRow::dispatch_types`] register.
pub const FRIENDLY_FIRE_DISPATCH_TYPES: u8 = 2;

pub const FRIENDLY_FIRE_SHOTS_PASS: u8 = 0;
pub const FRIENDLY_FIRE_SHOTS_STOP: u8 = 1;
/// Pass exactly the hits the row reduces to nothing.
pub const FRIENDLY_FIRE_SHOTS_DERIVED: u8 = 2;

/// One directed diverged row. Faction indices are content identities both
/// peers share through the mod digest. Damage types cross by name: the digest
/// does not cover the damage-type vocabulary, so peers may declare it in a
/// different order or set, and an index would name a different type.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct FriendlyFireWireRow {
    pub from_idx: u16,
    pub to_idx: u16,
    pub damage: f32,
    pub knockback: f32,
    pub dispatch: u8,
    /// Strictly ascending damage-type names under
    /// [`FRIENDLY_FIRE_DISPATCH_TYPES`]; empty otherwise.
    pub dispatch_types: Vec<String>,
    pub shots: u8,
}

/// Raw friendly-fire overlay record carried in
/// [`crate::wire::RawSnapshotMessage`], with its own baseline namespace beside
/// the faction-sentiment record's.
#[derive(Debug, Clone, PartialEq, Encode, Decode)]
pub struct RawFriendlyFireRecord {
    pub kind: u16,
    /// `FullBaseline` requires `false`; `Delta` requires `true`.
    pub has_baseline_ref: bool,
    pub baseline_ref: u32,
    /// The baseline this complete set establishes.
    pub baseline_id: u32,
    /// Every diverged row, in strictly ascending `(from_idx, to_idx)` order.
    pub rows: Vec<FriendlyFireWireRow>,
}

/// A record whose wire-local facts hold. The engine still checks its faction
/// indices against the installed faction registry and its damage-type names
/// against the installed vocabulary.
#[derive(Debug, Clone, PartialEq)]
pub enum FriendlyFireRecord {
    FullBaseline {
        baseline_id: u32,
        rows: Vec<FriendlyFireWireRow>,
    },
    Delta {
        baseline_ref: u32,
        new_baseline_id: u32,
        rows: Vec<FriendlyFireWireRow>,
    },
}

impl FriendlyFireRecord {
    /// The complete sparse set this record carries.
    #[must_use]
    pub fn rows(&self) -> &[FriendlyFireWireRow] {
        match self {
            Self::FullBaseline { rows, .. } | Self::Delta { rows, .. } => rows,
        }
    }

    #[must_use]
    pub fn is_full_baseline(&self) -> bool {
        matches!(self, Self::FullBaseline { .. })
    }

    #[must_use]
    pub fn baseline_id(&self) -> u32 {
        match self {
            Self::FullBaseline { baseline_id, .. } => *baseline_id,
            Self::Delta {
                new_baseline_id, ..
            } => *new_baseline_id,
        }
    }
}

/// Why a friendly-fire record must not reach the engine overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FriendlyFireValidationError {
    TooManyRows { count: usize },
    UnknownRecordKind(u16),
    BadBaselineCombination { kind: u16, has_ref: bool },
    ZeroBaselineId { kind: u16 },
    ZeroBaselineRef { kind: u16 },
    RowsNotStrictlySorted,
    InvalidScale { from_idx: u16, to_idx: u16 },
    UnknownDispatch { from_idx: u16, to_idx: u16 },
    InvalidDispatchTypes { from_idx: u16, to_idx: u16 },
    UnknownShots { from_idx: u16, to_idx: u16 },
}

impl std::fmt::Display for FriendlyFireValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyRows { count } => write!(
                f,
                "friendly-fire record carried {count} rows (max {MAX_FRIENDLY_FIRE_ROWS})"
            ),
            Self::UnknownRecordKind(kind) => write!(f, "unknown friendly-fire record kind {kind}"),
            Self::BadBaselineCombination { kind, has_ref } => write!(
                f,
                "illegal baseline combination for friendly-fire record kind {kind} (has_ref={has_ref})"
            ),
            Self::ZeroBaselineId { kind } => write!(
                f,
                "friendly-fire record kind {kind} used reserved baseline id 0"
            ),
            Self::ZeroBaselineRef { kind } => write!(
                f,
                "friendly-fire delta record kind {kind} used reserved baseline ref 0"
            ),
            Self::RowsNotStrictlySorted => write!(f, "friendly-fire rows were not strictly sorted"),
            Self::InvalidScale { from_idx, to_idx } => write!(
                f,
                "friendly-fire row ({from_idx}, {to_idx}) carried a negative or non-finite scale"
            ),
            Self::UnknownDispatch { from_idx, to_idx } => write!(
                f,
                "friendly-fire row ({from_idx}, {to_idx}) carried an unknown dispatch tag"
            ),
            Self::InvalidDispatchTypes { from_idx, to_idx } => write!(
                f,
                "friendly-fire row ({from_idx}, {to_idx}) carried a malformed dispatch type list"
            ),
            Self::UnknownShots { from_idx, to_idx } => write!(
                f,
                "friendly-fire row ({from_idx}, {to_idx}) carried an unknown shots tag"
            ),
        }
    }
}

impl std::error::Error for FriendlyFireValidationError {}

impl RawFriendlyFireRecord {
    /// Validate before the engine resolves any index or name. One malformed row
    /// rejects the whole record, keeping the client's overlay as it was.
    pub fn validate(&self) -> Result<FriendlyFireRecord, FriendlyFireValidationError> {
        if self.rows.len() > MAX_FRIENDLY_FIRE_ROWS {
            return Err(FriendlyFireValidationError::TooManyRows {
                count: self.rows.len(),
            });
        }
        if !self.has_baseline_ref && self.baseline_ref != 0 {
            return Err(FriendlyFireValidationError::BadBaselineCombination {
                kind: self.kind,
                has_ref: self.has_baseline_ref,
            });
        }
        if self.baseline_id == 0 {
            return Err(FriendlyFireValidationError::ZeroBaselineId { kind: self.kind });
        }
        if self.has_baseline_ref && self.baseline_ref == 0 {
            return Err(FriendlyFireValidationError::ZeroBaselineRef { kind: self.kind });
        }
        let mut previous = None;
        for row in &self.rows {
            validate_row(row)?;
            let key = (row.from_idx, row.to_idx);
            if previous.is_some_and(|previous| previous >= key) {
                return Err(FriendlyFireValidationError::RowsNotStrictlySorted);
            }
            previous = Some(key);
        }

        match self.kind {
            FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE if !self.has_baseline_ref => {
                Ok(FriendlyFireRecord::FullBaseline {
                    baseline_id: self.baseline_id,
                    rows: self.rows.clone(),
                })
            }
            FRIENDLY_FIRE_RECORD_KIND_DELTA if self.has_baseline_ref => {
                Ok(FriendlyFireRecord::Delta {
                    baseline_ref: self.baseline_ref,
                    new_baseline_id: self.baseline_id,
                    rows: self.rows.clone(),
                })
            }
            FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE | FRIENDLY_FIRE_RECORD_KIND_DELTA => {
                Err(FriendlyFireValidationError::BadBaselineCombination {
                    kind: self.kind,
                    has_ref: self.has_baseline_ref,
                })
            }
            kind => Err(FriendlyFireValidationError::UnknownRecordKind(kind)),
        }
    }
}

fn validate_row(row: &FriendlyFireWireRow) -> Result<(), FriendlyFireValidationError> {
    let (from_idx, to_idx) = (row.from_idx, row.to_idx);
    let valid_scale = |scale: f32| scale.is_finite() && scale >= 0.0;
    if !valid_scale(row.damage) || !valid_scale(row.knockback) {
        return Err(FriendlyFireValidationError::InvalidScale { from_idx, to_idx });
    }
    match row.dispatch {
        FRIENDLY_FIRE_DISPATCH_NONE | FRIENDLY_FIRE_DISPATCH_ALL => {
            if !row.dispatch_types.is_empty() {
                return Err(FriendlyFireValidationError::InvalidDispatchTypes { from_idx, to_idx });
            }
        }
        FRIENDLY_FIRE_DISPATCH_TYPES => {
            let types = &row.dispatch_types;
            if types.is_empty()
                || types.len() > MAX_FRIENDLY_FIRE_ROW_DISPATCH_TYPES
                || types.iter().any(|name| {
                    name.is_empty() || name.len() > MAX_FRIENDLY_FIRE_DISPATCH_TYPE_NAME_BYTES
                })
                || types.windows(2).any(|pair| pair[0] >= pair[1])
            {
                return Err(FriendlyFireValidationError::InvalidDispatchTypes { from_idx, to_idx });
            }
        }
        _ => return Err(FriendlyFireValidationError::UnknownDispatch { from_idx, to_idx }),
    }
    if !matches!(
        row.shots,
        FRIENDLY_FIRE_SHOTS_PASS | FRIENDLY_FIRE_SHOTS_STOP | FRIENDLY_FIRE_SHOTS_DERIVED
    ) {
        return Err(FriendlyFireValidationError::UnknownShots { from_idx, to_idx });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{decode, encode};

    fn row(from_idx: u16, to_idx: u16) -> FriendlyFireWireRow {
        FriendlyFireWireRow {
            from_idx,
            to_idx,
            damage: 0.0,
            knockback: 0.0,
            dispatch: FRIENDLY_FIRE_DISPATCH_TYPES,
            dispatch_types: names(&["bullet", "mend"]),
            shots: FRIENDLY_FIRE_SHOTS_DERIVED,
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| name.to_string()).collect()
    }

    fn full(rows: Vec<FriendlyFireWireRow>) -> RawFriendlyFireRecord {
        RawFriendlyFireRecord {
            kind: FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE,
            has_baseline_ref: false,
            baseline_ref: 0,
            baseline_id: 3,
            rows,
        }
    }

    #[test]
    fn friendly_fire_record_round_trips_and_validates() {
        let raw = full(vec![row(0, 2), row(2, 0)]);
        let decoded: RawFriendlyFireRecord = decode(&encode(&raw)).expect("record decodes");
        assert_eq!(decoded, raw);
        let typed = decoded.validate().expect("record is well formed");
        assert!(typed.is_full_baseline());
        assert_eq!(typed.baseline_id(), 3);
        assert_eq!(typed.rows(), raw.rows.as_slice());
        let delta = RawFriendlyFireRecord {
            kind: FRIENDLY_FIRE_RECORD_KIND_DELTA,
            has_baseline_ref: true,
            baseline_ref: 2,
            ..full(Vec::new())
        };
        assert_eq!(
            delta.validate(),
            Ok(FriendlyFireRecord::Delta {
                baseline_ref: 2,
                new_baseline_id: 3,
                rows: Vec::new(),
            })
        );
        let mut longest = row(0, 2);
        longest.dispatch_types = vec!["x".repeat(MAX_FRIENDLY_FIRE_DISPATCH_TYPE_NAME_BYTES)];
        assert!(full(vec![longest]).validate().is_ok());
    }

    #[test]
    fn malformed_friendly_fire_record_rejects_the_whole_set() {
        let rejects = |mutate: fn(&mut FriendlyFireWireRow)| {
            let mut bad = row(0, 3);
            mutate(&mut bad);
            full(vec![row(0, 2), bad]).validate().unwrap_err()
        };
        assert_eq!(
            rejects(|row| row.damage = f32::NAN),
            FriendlyFireValidationError::InvalidScale {
                from_idx: 0,
                to_idx: 3
            }
        );
        assert!(matches!(
            rejects(|row| row.knockback = -1.0),
            FriendlyFireValidationError::InvalidScale { .. }
        ));
        assert!(matches!(
            rejects(|row| row.dispatch = 9),
            FriendlyFireValidationError::UnknownDispatch { .. }
        ));
        for mutate in [
            (|row: &mut FriendlyFireWireRow| row.dispatch_types = names(&["mend", "bullet"]))
                as fn(&mut FriendlyFireWireRow),
            |row| row.dispatch_types = names(&["mend", "mend"]),
            |row| row.dispatch_types = names(&["", "mend"]),
            |row| {
                row.dispatch_types =
                    vec!["x".repeat(MAX_FRIENDLY_FIRE_DISPATCH_TYPE_NAME_BYTES + 1)]
            },
            |row| row.dispatch_types.clear(),
            |row| row.dispatch = FRIENDLY_FIRE_DISPATCH_ALL,
            |row| {
                row.dispatch_types = (0..=MAX_FRIENDLY_FIRE_ROW_DISPATCH_TYPES)
                    .map(|index| format!("t{index:04}"))
                    .collect()
            },
        ] {
            assert!(matches!(
                rejects(mutate),
                FriendlyFireValidationError::InvalidDispatchTypes { .. }
            ));
        }
        assert!(matches!(
            rejects(|row| row.shots = 3),
            FriendlyFireValidationError::UnknownShots { .. }
        ));
        assert_eq!(
            full(vec![row(0, 2), row(0, 2)]).validate(),
            Err(FriendlyFireValidationError::RowsNotStrictlySorted)
        );
        assert_eq!(
            full(
                (0..=MAX_FRIENDLY_FIRE_ROWS as u16)
                    .map(|to| row(0, to))
                    .collect()
            )
            .validate(),
            Err(FriendlyFireValidationError::TooManyRows {
                count: MAX_FRIENDLY_FIRE_ROWS + 1
            })
        );
        assert_eq!(
            RawFriendlyFireRecord {
                baseline_id: 0,
                ..full(Vec::new())
            }
            .validate(),
            Err(FriendlyFireValidationError::ZeroBaselineId {
                kind: FRIENDLY_FIRE_RECORD_KIND_FULL_BASELINE
            })
        );
        assert_eq!(
            RawFriendlyFireRecord {
                kind: FRIENDLY_FIRE_RECORD_KIND_DELTA,
                has_baseline_ref: true,
                ..full(Vec::new())
            }
            .validate(),
            Err(FriendlyFireValidationError::ZeroBaselineRef {
                kind: FRIENDLY_FIRE_RECORD_KIND_DELTA
            })
        );
    }
}
