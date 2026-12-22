// Live friendly-fire rows a script wrote over the authored table.
// See: context/lib/entity_model.md §Components (Allegiance) · context/lib/networking.md §Admission and content parity

use std::sync::atomic::{AtomicU64, Ordering};

use postretro_foundation::defense::DefenseVocabulary;

use super::{FactionRegistry, FriendlyFireDispatch, FriendlyFireRow, faction_index};

/// Most diverged directed pairs the live overlay holds. Its own envelope, not
/// sentiment's: the two overlays change for different reasons.
pub const MAX_FRIENDLY_FIRE_OVERRIDES: usize = 4096;

/// Highest faction index a live row can name: the snapshot record carries u16.
pub const MAX_FRIENDLY_FIRE_FACTION_INDEX: usize = u16::MAX as usize;

/// Most damage types one row's `dispatch` may list, live or authored. Bounds
/// the snapshot record a client decodes; the authored table holds to it too
/// (`FactionRegistry::with_friendly_fire`).
pub const MAX_FRIENDLY_FIRE_DISPATCH_TYPES: usize = 256;

static NEXT_FRIENDLY_FIRE_GENERATION: AtomicU64 = AtomicU64::new(1);

/// Host-authoritative rows that diverge from the authored friendly-fire table,
/// sorted by `(from, to)`. A row equal to the pair's authored row, or to the
/// default row a pair without its own takes, is absent, so restoring a
/// baseline leaves nothing to save or send.
#[derive(Clone, Debug, Default)]
pub struct FriendlyFireState {
    overrides: Vec<FriendlyFireOverride>,
    /// Changes only when the sparse set, or what its rows lower to, changes.
    /// Snapshot production reuses its lowered record on unchanged frames.
    generation: u64,
}

#[derive(Clone, Debug, PartialEq)]
struct FriendlyFireOverride {
    from: usize,
    to: usize,
    row: FriendlyFireRow,
}

impl PartialEq for FriendlyFireState {
    fn eq(&self, other: &Self) -> bool {
        self.overrides == other.overrides
    }
}

/// Why a live friendly-fire write cannot enter the overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FriendlyFireMutationError {
    InvalidFactionIndex(f32),
    FactionIndexNotWireRepresentable(usize),
    TooManyDispatchTypes(usize),
    CapacityExceeded,
}

impl std::fmt::Display for FriendlyFireMutationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidFactionIndex(value) => write!(
                f,
                "faction index {value} is not an exact non-negative integer"
            ),
            Self::FactionIndexNotWireRepresentable(index) => write!(
                f,
                "faction index {index} exceeds the u16 friendly-fire wire representation"
            ),
            Self::TooManyDispatchTypes(count) => write!(
                f,
                "`dispatch` lists {count} damage types (max {MAX_FRIENDLY_FIRE_DISPATCH_TYPES})"
            ),
            Self::CapacityExceeded => write!(
                f,
                "live friendly-fire overlay exceeds {MAX_FRIENDLY_FIRE_OVERRIDES} diverged pairs"
            ),
        }
    }
}

impl std::error::Error for FriendlyFireMutationError {}

impl FriendlyFireState {
    pub(super) const EMPTY: Self = Self {
        overrides: Vec::new(),
        generation: 0,
    };

    /// The live row for this directed pair, if it diverges from the table.
    pub fn get(&self, from: f32, to: f32) -> Option<&FriendlyFireRow> {
        if self.overrides.is_empty() {
            return None;
        }
        let pair = (faction_index(from)?, faction_index(to)?);
        self.overrides
            .binary_search_by_key(&pair, |override_| (override_.from, override_.to))
            .ok()
            .map(|index| &self.overrides[index].row)
    }

    /// Write a live row for a directed pair. `baseline` is the row the table
    /// gives the pair; a row equal to it leaves the pair without an override.
    /// Fails before mutation when the write cannot cross the snapshot wire.
    pub fn set(
        &mut self,
        from: f32,
        to: f32,
        row: FriendlyFireRow,
        baseline: &FriendlyFireRow,
    ) -> Result<bool, FriendlyFireMutationError> {
        let pair = resolved_pair(from, to)?;
        if let FriendlyFireDispatch::Types(names) = row.dispatch()
            && names.len() > MAX_FRIENDLY_FIRE_DISPATCH_TYPES
        {
            return Err(FriendlyFireMutationError::TooManyDispatchTypes(names.len()));
        }
        let changed = match self
            .overrides
            .binary_search_by_key(&pair, |override_| (override_.from, override_.to))
        {
            Ok(index) if row == *baseline => {
                self.overrides.remove(index);
                true
            }
            Ok(index) if self.overrides[index].row == row => false,
            Ok(index) => {
                self.overrides[index].row = row;
                true
            }
            Err(_) if row == *baseline => false,
            Err(index) => {
                if self.overrides.len() >= MAX_FRIENDLY_FIRE_OVERRIDES {
                    return Err(FriendlyFireMutationError::CapacityExceeded);
                }
                self.overrides.insert(
                    index,
                    FriendlyFireOverride {
                        from: pair.0,
                        to: pair.1,
                        row,
                    },
                );
                true
            }
        };
        if changed {
            self.mark_mutated();
        }
        Ok(changed)
    }

    /// Mutation stamp for snapshot cache invalidation.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The diverged rows in ascending `(from, to)` order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (usize, usize, &FriendlyFireRow)> + '_ {
        self.overrides
            .iter()
            .map(|override_| (override_.from, override_.to, &override_.row))
    }

    /// Rebase after the faction content or damage vocabulary is replaced. A
    /// row naming a faction or a `dispatch` damage type the mod no longer
    /// declares drops whole with a warning; one now equal to its refreshed
    /// baseline drops silently; the rest stay.
    pub(super) fn rebase(&mut self, baseline: &FactionRegistry, defense: &DefenseVocabulary) {
        if self.overrides.is_empty() {
            return;
        }
        self.overrides.retain(|override_| {
            let (Some(from), Some(to)) = (
                baseline.resolved_name(override_.from),
                baseline.resolved_name(override_.to),
            ) else {
                log::warn!(
                    "[Allegiance] dropping the live friendly-fire row from faction index {} to {}: the mod no longer declares the pair",
                    override_.from,
                    override_.to
                );
                return false;
            };
            if let FriendlyFireDispatch::Types(names) = override_.row.dispatch()
                && let Some(missing) = names.iter().find(|name| defense.type_index(name).is_none())
            {
                log::warn!(
                    "[Allegiance] dropping the live friendly-fire row from `{from}` to `{to}`: its `dispatch` names damage type `{missing}`, which the mod no longer declares"
                );
                return false;
            }
            override_.row
                != *baseline.friendly_fire_row(override_.from as f32, override_.to as f32)
        });
        // Unconditional: the snapshot lowering checks each row's damage types
        // against the reloaded vocabulary, so its cached record must rebuild.
        self.mark_mutated();
    }

    fn mark_mutated(&mut self) {
        self.generation = NEXT_FRIENDLY_FIRE_GENERATION.fetch_add(1, Ordering::Relaxed);
    }
}

fn resolved_pair(from: f32, to: f32) -> Result<(usize, usize), FriendlyFireMutationError> {
    let index = |value: f32| {
        let index =
            faction_index(value).ok_or(FriendlyFireMutationError::InvalidFactionIndex(value))?;
        if index > MAX_FRIENDLY_FIRE_FACTION_INDEX {
            return Err(FriendlyFireMutationError::FactionIndexNotWireRepresentable(
                index,
            ));
        }
        Ok(index)
    };
    Ok((index(from)?, index(to)?))
}

#[cfg(test)]
mod tests {
    use log::Level;
    use postretro_foundation::defense::DamageTypeDeclaration;
    use postretro_test_log_capture::LogCapture;

    use super::*;
    use crate::data_registry::{
        DataRegistry, FactionDescriptor, FactionSentimentState, FriendlyFireDefaultsDescriptor,
        FriendlyFireDescriptor, FriendlyFireRowDescriptor, LiveFriendlyFire, PLAYER_FACTION_INDEX,
    };

    const DRONES: f32 = 2.0;
    const RAIDERS: f32 = 3.0;

    fn factions(rows: Vec<FriendlyFireDescriptor>) -> FactionRegistry {
        FactionRegistry::from_descriptors(vec![
            FactionDescriptor {
                name: "drones".to_string(),
            },
            FactionDescriptor {
                name: "raiders".to_string(),
            },
        ])
        .unwrap()
        .with_friendly_fire(
            rows,
            &FriendlyFireDefaultsDescriptor {
                same_faction: None,
                cross_faction: Some(FriendlyFireRowDescriptor::damage(0.5)),
            },
        )
        .unwrap()
    }

    fn pair(from: &str, to: &str, damage: f32) -> FriendlyFireDescriptor {
        FriendlyFireDescriptor {
            from_faction: from.to_string(),
            to_faction: to.to_string(),
            row: FriendlyFireRowDescriptor::damage(damage),
        }
    }

    fn row(damage: f32) -> FriendlyFireRow {
        FriendlyFireRow::from_descriptor(&FriendlyFireRowDescriptor::damage(damage)).unwrap()
    }

    fn mend_only() -> FriendlyFireRow {
        FriendlyFireRow::from_descriptor(&FriendlyFireRowDescriptor {
            dispatch: Some(FriendlyFireDispatch::Types(vec!["mend".to_string()])),
            ..FriendlyFireRowDescriptor::damage(0.0)
        })
        .unwrap()
    }

    fn vocabulary(names: &[&str]) -> DefenseVocabulary {
        DefenseVocabulary {
            damage_types: names
                .iter()
                .map(|name| DamageTypeDeclaration {
                    name: name.to_string(),
                    matrix: Default::default(),
                })
                .collect(),
            ..Default::default()
        }
    }

    fn set(
        state: &mut FriendlyFireState,
        table: &FactionRegistry,
        from: f32,
        to: f32,
        live: FriendlyFireRow,
    ) {
        state
            .set(from, to, live, table.friendly_fire_row(from, to))
            .unwrap();
    }

    #[test]
    fn live_read_prefers_the_overlay_and_keeps_the_table_elsewhere() {
        let table = factions(vec![pair("drones", "raiders", 0.0)]);
        let mut state = FriendlyFireState::default();
        set(&mut state, &table, DRONES, RAIDERS, row(1.0));
        let live = LiveFriendlyFire::new(&table, &state);
        assert_eq!(live.verdict(DRONES, RAIDERS, None).damage_scale, 1.0);
        assert_eq!(live.verdict(RAIDERS, DRONES, None).damage_scale, 0.5);
        assert_eq!(
            LiveFriendlyFire::with_empty_overlay(&table)
                .verdict(DRONES, RAIDERS, None)
                .damage_scale,
            0.0
        );
    }

    #[test]
    fn set_back_to_the_table_row_leaves_no_override() {
        let table = factions(vec![pair("drones", "raiders", 0.0)]);
        let mut state = FriendlyFireState::default();
        // An authored row, the mod's cross default and the engine's same default.
        for (from, to) in [
            (DRONES, RAIDERS),
            (RAIDERS, DRONES),
            (PLAYER_FACTION_INDEX, PLAYER_FACTION_INDEX),
        ] {
            set(&mut state, &table, from, to, row(0.75));
        }
        assert_eq!(state.iter().len(), 3);
        let before = state.generation();
        set(&mut state, &table, DRONES, RAIDERS, row(0.0));
        set(&mut state, &table, RAIDERS, DRONES, row(0.5));
        set(
            &mut state,
            &table,
            PLAYER_FACTION_INDEX,
            PLAYER_FACTION_INDEX,
            row(0.0),
        );
        assert_eq!(state.iter().len(), 0);
        assert_ne!(state.generation(), before);
        let unchanged = state.generation();
        set(&mut state, &table, DRONES, RAIDERS, row(0.0));
        assert_eq!(
            state.generation(),
            unchanged,
            "a no-op write keeps the cache"
        );
    }

    #[test]
    fn writes_past_the_wire_envelope_fail_before_mutation() {
        let table = factions(Vec::new());
        let mut state = FriendlyFireState::default();
        let baseline = table.friendly_fire_row(DRONES, RAIDERS).clone();
        assert_eq!(
            state.set(65_536.0, DRONES, row(1.0), &baseline),
            Err(FriendlyFireMutationError::FactionIndexNotWireRepresentable(
                65_536
            ))
        );
        assert_eq!(
            state.set(0.5, DRONES, row(1.0), &baseline),
            Err(FriendlyFireMutationError::InvalidFactionIndex(0.5))
        );
        let long = FriendlyFireRow::from_descriptor(&FriendlyFireRowDescriptor {
            dispatch: Some(FriendlyFireDispatch::Types(
                (0..=MAX_FRIENDLY_FIRE_DISPATCH_TYPES)
                    .map(|index| format!("t{index}"))
                    .collect(),
            )),
            ..FriendlyFireRowDescriptor::damage(0.0)
        })
        .unwrap();
        assert!(matches!(
            state.set(DRONES, RAIDERS, long, &baseline),
            Err(FriendlyFireMutationError::TooManyDispatchTypes(_))
        ));
        for to in 0..MAX_FRIENDLY_FIRE_OVERRIDES {
            state
                .set(DRONES, to as f32 + 10.0, row(0.25), &baseline)
                .unwrap();
        }
        assert_eq!(
            state.set(RAIDERS, RAIDERS, row(0.25), &baseline),
            Err(FriendlyFireMutationError::CapacityExceeded)
        );
        assert_eq!(state.iter().len(), MAX_FRIENDLY_FIRE_OVERRIDES);
    }

    // A refresh that makes an authored row equal a live one drops that
    // overlay row; a diverged one stays.
    #[test]
    fn rebase_drops_rows_equal_to_the_refreshed_table_and_keeps_diverged_ones() {
        let mut registry = DataRegistry::new();
        let mut sentiment = FactionSentimentState::default();
        let mut state = FriendlyFireState::default();
        registry.replace_factions(
            factions(vec![pair("drones", "raiders", 0.0)]),
            &mut sentiment,
            &mut state,
        );
        set(&mut state, &registry.factions, DRONES, RAIDERS, row(1.0));
        set(&mut state, &registry.factions, RAIDERS, DRONES, row(0.25));
        registry.replace_factions(
            factions(vec![pair("drones", "raiders", 1.0)]),
            &mut sentiment,
            &mut state,
        );
        assert!(state.get(DRONES, RAIDERS).is_none());
        assert_eq!(state.get(RAIDERS, DRONES), Some(&row(0.25)));
    }

    // A dropped type removes the whole row with one warning; a reorder keeps it,
    // naming the same type.
    #[test]
    fn rebase_drops_rows_naming_undeclared_damage_types() {
        let mut registry = DataRegistry::new();
        registry.defense = std::sync::Arc::new(vocabulary(&["bullet", "mend"]));
        let mut sentiment = FactionSentimentState::default();
        let mut state = FriendlyFireState::default();
        registry.replace_factions(factions(Vec::new()), &mut sentiment, &mut state);
        set(&mut state, &registry.factions, DRONES, RAIDERS, mend_only());
        set(&mut state, &registry.factions, RAIDERS, DRONES, row(0.25));

        registry.defense = std::sync::Arc::new(vocabulary(&["mend", "bullet"]));
        let before = state.generation();
        registry.replace_factions(factions(Vec::new()), &mut sentiment, &mut state);
        assert_eq!(state.get(DRONES, RAIDERS), Some(&mend_only()));
        assert_ne!(state.generation(), before, "the wire indices moved");

        registry.defense = std::sync::Arc::new(vocabulary(&["bullet"]));
        let capture = LogCapture::start();
        registry.replace_factions(factions(Vec::new()), &mut sentiment, &mut state);
        capture.assert_logged_once(
            Level::Warn,
            "dropping the live friendly-fire row from `drones` to `raiders`: its `dispatch` names damage type `mend`, which the mod no longer declares",
        );
        assert!(state.get(DRONES, RAIDERS).is_none());
        assert_eq!(state.get(RAIDERS, DRONES), Some(&row(0.25)));
    }
}
