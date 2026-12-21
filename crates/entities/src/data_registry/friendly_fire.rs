// Friendly-fire rows: what a landed hit from one faction does to another.
// See: context/lib/entity_model.md §Components (Allegiance)

use super::{
    FactionRegistry, FriendlyFireMutationError, FriendlyFireState,
    MAX_FRIENDLY_FIRE_DISPATCH_TYPES, faction_index,
};

/// Which hits a row lets register: impact policies, awareness, damage
/// recency, retaliation and credit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FriendlyFireDispatch {
    All,
    None,
    /// Damage type names. Names, not vocabulary indices, so a reload that
    /// reorders the mod's damage types keeps each row on the same type.
    /// Canonical rows hold them sorted and unique, and never empty.
    Types(Vec<String>),
}

/// Whether a shot passes the victim's body or stops on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FriendlyFireShots {
    Pass,
    Stop,
    /// Pass exactly the hits the row reduces to nothing. A canonical row keeps
    /// this only where the answer depends on the damage type.
    Derived,
}

/// One row as authored: only `damage` is required.
#[derive(Clone, Debug, PartialEq)]
pub struct FriendlyFireRowDescriptor {
    pub damage: f32,
    /// Omitted: the damage scale.
    pub knockback: Option<f32>,
    /// Omitted: every hit registers when `damage > 0`, none otherwise.
    pub dispatch: Option<FriendlyFireDispatch>,
    /// Omitted: [`FriendlyFireShots::Derived`], which `Some` may also name.
    pub shots: Option<FriendlyFireShots>,
}

impl FriendlyFireRowDescriptor {
    /// A row authoring `damage` alone.
    pub fn damage(damage: f32) -> Self {
        Self {
            damage,
            knockback: None,
            dispatch: None,
            shots: None,
        }
    }
}

/// One directed pair's authored row, by faction name.
#[derive(Clone, Debug, PartialEq)]
pub struct FriendlyFireDescriptor {
    pub from_faction: String,
    pub to_faction: String,
    pub row: FriendlyFireRowDescriptor,
}

/// The mod's rows for pairs without their own. `None` keeps the engine's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FriendlyFireDefaultsDescriptor {
    pub same_faction: Option<FriendlyFireRowDescriptor>,
    pub cross_faction: Option<FriendlyFireRowDescriptor>,
}

/// A row with every default written out, so two encodings that behave alike
/// compare, and later hash, equal.
#[derive(Clone, Debug, PartialEq)]
pub struct FriendlyFireRow {
    damage: f32,
    knockback: f32,
    dispatch: FriendlyFireDispatch,
    shots: FriendlyFireShots,
}

/// What one hit's row does to it, for one attacker faction, victim faction
/// and damage type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FriendlyFireVerdict {
    pub damage_scale: f32,
    pub knockback_scale: f32,
    /// Whether this hit, of this damage type, registers.
    pub registers: bool,
    /// Whether a shot passes the victim's body.
    pub passes: bool,
}

impl FriendlyFireVerdict {
    /// A hit no row reads: unaligned on either side, self-hits, and hits whose
    /// producer names no attacker.
    pub const IDENTITY: Self = Self {
        damage_scale: 1.0,
        knockback_scale: 1.0,
        registers: true,
        passes: false,
    };

    /// No damage, no push and nothing registers: a non-event that skips
    /// knockback, the damage chokepoint and impact dispatch alike.
    pub fn is_reduced_to_nothing(&self) -> bool {
        self.damage_scale == 0.0 && self.knockback_scale == 0.0 && !self.registers
    }
}

impl FriendlyFireRow {
    /// The engine's same-faction row, `{ damage: 0 }`: nothing lands and
    /// shots pass.
    pub const ENGINE_SAME_FACTION: Self = Self {
        damage: 0.0,
        knockback: 0.0,
        dispatch: FriendlyFireDispatch::None,
        shots: FriendlyFireShots::Pass,
    };

    /// The engine's cross-faction row, `{ damage: 1 }`: the hit lands in full.
    pub const ENGINE_CROSS_FACTION: Self = Self {
        damage: 1.0,
        knockback: 1.0,
        dispatch: FriendlyFireDispatch::All,
        shots: FriendlyFireShots::Stop,
    };

    /// Validate an authored row and write out its defaults. Errors name the
    /// offending key; the caller names the row.
    pub fn from_descriptor(descriptor: &FriendlyFireRowDescriptor) -> Result<Self, String> {
        let damage = canonical_scale("damage", descriptor.damage)?;
        let knockback = match descriptor.knockback {
            Some(knockback) => canonical_scale("knockback", knockback)?,
            None => damage,
        };
        let dispatch = match &descriptor.dispatch {
            None if damage > 0.0 => FriendlyFireDispatch::All,
            None => FriendlyFireDispatch::None,
            Some(FriendlyFireDispatch::Types(names)) => {
                let mut names = names.clone();
                names.sort_unstable();
                names.dedup();
                if names.is_empty() {
                    FriendlyFireDispatch::None
                } else {
                    FriendlyFireDispatch::Types(names)
                }
            }
            Some(dispatch) => dispatch.clone(),
        };
        let shots = match descriptor.shots {
            Some(FriendlyFireShots::Pass) => FriendlyFireShots::Pass,
            Some(FriendlyFireShots::Stop) => FriendlyFireShots::Stop,
            // Only a zero-scale row whose dispatch lists types answers per
            // type; every other row derives one answer for every hit.
            Some(FriendlyFireShots::Derived) | None if damage > 0.0 || knockback > 0.0 => {
                FriendlyFireShots::Stop
            }
            Some(FriendlyFireShots::Derived) | None => match dispatch {
                FriendlyFireDispatch::All => FriendlyFireShots::Stop,
                FriendlyFireDispatch::None => FriendlyFireShots::Pass,
                FriendlyFireDispatch::Types(_) => FriendlyFireShots::Derived,
            },
        };
        Ok(Self {
            damage,
            knockback,
            dispatch,
            shots,
        })
    }

    pub fn damage(&self) -> f32 {
        self.damage
    }

    pub fn knockback(&self) -> f32 {
        self.knockback
    }

    pub fn dispatch(&self) -> &FriendlyFireDispatch {
        &self.dispatch
    }

    pub fn shots(&self) -> FriendlyFireShots {
        self.shots
    }

    /// This row's verdict for a hit dealing `damage_type`, the dealt type's
    /// name (`None` for untyped damage, which no type list names).
    pub fn verdict(&self, damage_type: Option<&str>) -> FriendlyFireVerdict {
        let registers = match &self.dispatch {
            FriendlyFireDispatch::All => true,
            FriendlyFireDispatch::None => false,
            FriendlyFireDispatch::Types(names) => damage_type.is_some_and(|dealt| {
                names
                    .binary_search_by(|name| name.as_str().cmp(dealt))
                    .is_ok()
            }),
        };
        let mut verdict = FriendlyFireVerdict {
            damage_scale: self.damage,
            knockback_scale: self.knockback,
            registers,
            passes: false,
        };
        verdict.passes = match self.shots {
            FriendlyFireShots::Pass => true,
            FriendlyFireShots::Stop => false,
            FriendlyFireShots::Derived => verdict.is_reduced_to_nothing(),
        };
        verdict
    }
}

/// Scales are finite and non-negative; a negative zero folds to zero so it
/// hashes as the zero it behaves as.
/// An authored row, held to the live overlay's `dispatch` cap so the table
/// never holds a row a live write could not restore. Counts the
/// deduplicated list, as the overlay does.
fn authored_row(descriptor: &FriendlyFireRowDescriptor) -> Result<FriendlyFireRow, String> {
    let row = FriendlyFireRow::from_descriptor(descriptor)?;
    if let FriendlyFireDispatch::Types(names) = row.dispatch()
        && names.len() > MAX_FRIENDLY_FIRE_DISPATCH_TYPES
    {
        return Err(FriendlyFireMutationError::TooManyDispatchTypes(names.len()).to_string());
    }
    Ok(row)
}

fn canonical_scale(key: &str, value: f32) -> Result<f32, String> {
    if !value.is_finite() || value < 0.0 {
        return Err(format!("`{key}` must be finite and >= 0, got {value}"));
    }
    Ok(if value == 0.0 { 0.0 } else { value })
}

#[derive(Clone, Debug, PartialEq)]
struct FriendlyFirePairRow {
    from: usize,
    to: usize,
    row: FriendlyFireRow,
}

/// Authored directed rows plus the two default rows, resolved to faction
/// indices.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FriendlyFireTable {
    /// Sorted by `(from, to)`: a hit's lookup is one binary search and
    /// allocates nothing.
    rows: Vec<FriendlyFirePairRow>,
    same_faction: FriendlyFireRow,
    cross_faction: FriendlyFireRow,
}

impl FriendlyFireTable {
    const ENGINE_DEFAULTS: Self = Self {
        rows: Vec::new(),
        same_faction: FriendlyFireRow::ENGINE_SAME_FACTION,
        cross_faction: FriendlyFireRow::ENGINE_CROSS_FACTION,
    };

    fn row(&self, pair: Option<(usize, usize)>, same_faction: bool) -> &FriendlyFireRow {
        pair.and_then(|pair| {
            self.rows
                .binary_search_by_key(&pair, |row| (row.from, row.to))
                .ok()
        })
        .map_or(
            if same_faction {
                &self.same_faction
            } else {
                &self.cross_faction
            },
            |index| &self.rows[index].row,
        )
    }
}

impl Default for FriendlyFireTable {
    fn default() -> Self {
        Self::ENGINE_DEFAULTS
    }
}

/// Borrowed friendly-fire content for compatibility hashing. Construction
/// binds every table field, so a new one needs an explicit hashing decision.
#[derive(Clone, Copy, Debug)]
pub struct FriendlyFireCompatibility<'a> {
    rows: &'a [FriendlyFirePairRow],
    same_faction: &'a FriendlyFireRow,
    cross_faction: &'a FriendlyFireRow,
}

impl<'a> FriendlyFireCompatibility<'a> {
    pub(super) fn new(table: &'a FriendlyFireTable) -> Self {
        let FriendlyFireTable {
            rows,
            same_faction,
            cross_faction,
        } = table;
        Self {
            rows,
            same_faction,
            cross_faction,
        }
    }

    /// The row a same-faction pair without its own takes.
    pub fn same_faction(&self) -> &'a FriendlyFireRow {
        self.same_faction
    }

    /// The row a cross-faction pair without its own takes.
    pub fn cross_faction(&self) -> &'a FriendlyFireRow {
        self.cross_faction
    }

    /// Directed pair rows in ascending `(from, to)` order.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = (usize, usize, &'a FriendlyFireRow)> + 'a {
        self.rows.iter().map(|pair_row| {
            let FriendlyFirePairRow { from, to, row } = pair_row;
            (*from, *to, row)
        })
    }
}

impl FactionRegistry {
    /// Replace the friendly-fire table with directed rows between declared or
    /// reserved factions ([`Self::resolve_name`]) and the mod's default rows.
    /// Fails, naming the row, on an undeclared faction, a duplicate directed
    /// pair, an invalid scale or a `dispatch` list longer than a live row may
    /// hold ([`MAX_FRIENDLY_FIRE_DISPATCH_TYPES`]).
    pub fn with_friendly_fire(
        mut self,
        rows: impl AsRef<[FriendlyFireDescriptor]>,
        defaults: &FriendlyFireDefaultsDescriptor,
    ) -> Result<Self, String> {
        let default_row = |label: &str, row: &Option<FriendlyFireRowDescriptor>, engine| {
            row.as_ref().map_or(Ok(engine), |row| {
                authored_row(row)
                    .map_err(|error| format!("friendly-fire default `{label}`: {error}"))
            })
        };
        let mut table = FriendlyFireTable {
            rows: Vec::with_capacity(rows.as_ref().len()),
            same_faction: default_row(
                "sameFaction",
                &defaults.same_faction,
                FriendlyFireRow::ENGINE_SAME_FACTION,
            )?,
            cross_faction: default_row(
                "crossFaction",
                &defaults.cross_faction,
                FriendlyFireRow::ENGINE_CROSS_FACTION,
            )?,
        };
        for entry in rows.as_ref() {
            let label = format!(
                "friendly-fire row from `{}` to `{}`",
                entry.from_faction, entry.to_faction
            );
            let row = authored_row(&entry.row).map_err(|error| format!("{label}: {error}"))?;
            let resolve = |name: &str| {
                self.resolve_name(name)
                    .and_then(faction_index)
                    .ok_or_else(|| format!("{label} references undeclared faction `{name}`"))
            };
            let pair = (resolve(&entry.from_faction)?, resolve(&entry.to_faction)?);
            match table
                .rows
                .binary_search_by_key(&pair, |row| (row.from, row.to))
            {
                Ok(_) => return Err(format!("duplicate {label}")),
                Err(index) => table.rows.insert(
                    index,
                    FriendlyFirePairRow {
                        from: pair.0,
                        to: pair.1,
                        row,
                    },
                ),
            }
        }
        self.friendly_fire = table;
        Ok(self)
    }

    /// The row a hit from `from` onto `to` reads: the pair's own, else the
    /// same- or cross-faction default.
    pub fn friendly_fire_row(&self, from: f32, to: f32) -> &FriendlyFireRow {
        self.friendly_fire
            .row(self.resolved_pair(from, to), from == to)
    }
}

/// The friendly-fire read every hit producer takes: the live overlay over the
/// authored table. Passed by value from the tick that owns both, so the
/// overlay borrow is taken once per resolve, never per candidate.
#[derive(Clone, Copy, Debug)]
pub struct LiveFriendlyFire<'a> {
    baseline: &'a FactionRegistry,
    overlay: &'a FriendlyFireState,
}

impl<'a> LiveFriendlyFire<'a> {
    pub fn new(baseline: &'a FactionRegistry, overlay: &'a FriendlyFireState) -> Self {
        Self { baseline, overlay }
    }

    /// The authored table alone, for reads no script write can reach: focused
    /// tests and paths that land no hit.
    pub fn with_empty_overlay(baseline: &'a FactionRegistry) -> Self {
        static EMPTY_OVERLAY: FriendlyFireState = FriendlyFireState::EMPTY;
        Self::new(baseline, &EMPTY_OVERLAY)
    }

    /// A read with no authored rows: paths that land no hit (weapon equip)
    /// and headless fixtures that author no factions.
    pub fn engine_defaults() -> LiveFriendlyFire<'static> {
        static ENGINE_DEFAULTS: FactionRegistry = FactionRegistry {
            descriptors: Vec::new(),
            relationship_overrides: Vec::new(),
            faction_sentiment_decay: 0.0,
            friendly_fire: FriendlyFireTable::ENGINE_DEFAULTS,
        };
        LiveFriendlyFire::with_empty_overlay(&ENGINE_DEFAULTS)
    }

    /// The row a hit from `attacker` onto `victim` faction reads: the live
    /// row, else the authored one.
    pub fn row(&self, attacker: f32, victim: f32) -> &'a FriendlyFireRow {
        self.overlay
            .get(attacker, victim)
            .unwrap_or_else(|| self.baseline.friendly_fire_row(attacker, victim))
    }

    /// The verdict for a hit from `attacker` onto `victim` faction dealing
    /// `damage_type`, by name.
    pub fn verdict(
        &self,
        attacker: f32,
        victim: f32,
        damage_type: Option<&str>,
    ) -> FriendlyFireVerdict {
        self.row(attacker, victim).verdict(damage_type)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_registry::{
        DEFAULT_ENEMY_FACTION_INDEX, DEFAULT_ENEMY_FACTION_NAME, FactionDescriptor,
        PLAYER_FACTION_INDEX, PLAYER_FACTION_NAME,
    };

    fn factions() -> FactionRegistry {
        FactionRegistry::from_descriptors(vec![
            FactionDescriptor {
                name: "drones".to_string(),
            },
            FactionDescriptor {
                name: "raiders".to_string(),
            },
        ])
        .expect("factions are valid")
    }

    fn pair(from: &str, to: &str, row: FriendlyFireRowDescriptor) -> FriendlyFireDescriptor {
        FriendlyFireDescriptor {
            from_faction: from.to_string(),
            to_faction: to.to_string(),
            row,
        }
    }

    fn row(descriptor: FriendlyFireRowDescriptor) -> FriendlyFireRow {
        FriendlyFireRow::from_descriptor(&descriptor).expect("row is valid")
    }

    #[test]
    fn engine_default_rows_are_the_canonical_brief_rows() {
        assert_eq!(
            row(FriendlyFireRowDescriptor::damage(0.0)),
            FriendlyFireRow::ENGINE_SAME_FACTION
        );
        assert_eq!(
            row(FriendlyFireRowDescriptor::damage(1.0)),
            FriendlyFireRow::ENGINE_CROSS_FACTION
        );
        let same = FriendlyFireRow::ENGINE_SAME_FACTION.verdict(None);
        assert!(same.is_reduced_to_nothing());
        assert!(same.passes);
        assert_eq!(
            FriendlyFireRow::ENGINE_CROSS_FACTION.verdict(None),
            FriendlyFireVerdict::IDENTITY
        );
    }

    #[test]
    fn equivalent_row_encodings_canonicalize_equal() {
        assert_eq!(
            row(FriendlyFireRowDescriptor {
                shots: Some(FriendlyFireShots::Derived),
                ..FriendlyFireRowDescriptor::damage(0.5)
            }),
            row(FriendlyFireRowDescriptor {
                knockback: Some(0.5),
                dispatch: Some(FriendlyFireDispatch::All),
                shots: Some(FriendlyFireShots::Stop),
                ..FriendlyFireRowDescriptor::damage(0.5)
            })
        );
        assert_eq!(
            row(FriendlyFireRowDescriptor {
                dispatch: Some(FriendlyFireDispatch::Types(Vec::new())),
                ..FriendlyFireRowDescriptor::damage(0.0)
            }),
            row(FriendlyFireRowDescriptor {
                knockback: Some(-0.0),
                dispatch: Some(FriendlyFireDispatch::None),
                shots: Some(FriendlyFireShots::Pass),
                ..FriendlyFireRowDescriptor::damage(-0.0)
            })
        );
        assert_eq!(
            row(FriendlyFireRowDescriptor {
                dispatch: Some(FriendlyFireDispatch::Types(vec![
                    "mend".to_string(),
                    "bolt".to_string(),
                    "mend".to_string(),
                ])),
                ..FriendlyFireRowDescriptor::damage(0.0)
            }),
            row(FriendlyFireRowDescriptor {
                dispatch: Some(FriendlyFireDispatch::Types(vec![
                    "bolt".to_string(),
                    "mend".to_string(),
                ])),
                ..FriendlyFireRowDescriptor::damage(0.0)
            })
        );
    }

    #[test]
    fn type_list_row_registers_and_stops_only_listed_types() {
        let mend_only = row(FriendlyFireRowDescriptor {
            dispatch: Some(FriendlyFireDispatch::Types(vec!["mend".to_string()])),
            ..FriendlyFireRowDescriptor::damage(0.0)
        });
        assert_eq!(mend_only.shots(), FriendlyFireShots::Derived);
        let mend = mend_only.verdict(Some("mend"));
        assert!(mend.registers && !mend.passes && !mend.is_reduced_to_nothing());
        for other in [Some("bullet"), None] {
            let bullet = mend_only.verdict(other);
            assert!(bullet.is_reduced_to_nothing() && bullet.passes);
        }
        let knockback_only = row(FriendlyFireRowDescriptor {
            knockback: Some(1.0),
            ..FriendlyFireRowDescriptor::damage(0.0)
        })
        .verdict(None);
        assert!(!knockback_only.is_reduced_to_nothing() && !knockback_only.passes);
    }

    #[test]
    fn invalid_scales_are_refused_naming_the_key() {
        for (descriptor, key) in [
            (FriendlyFireRowDescriptor::damage(-1.0), "damage"),
            (FriendlyFireRowDescriptor::damage(f32::NAN), "damage"),
            (
                FriendlyFireRowDescriptor {
                    knockback: Some(f32::INFINITY),
                    ..FriendlyFireRowDescriptor::damage(1.0)
                },
                "knockback",
            ),
        ] {
            let error = FriendlyFireRow::from_descriptor(&descriptor).unwrap_err();
            assert!(error.contains(&format!("`{key}`")), "{error}");
        }
    }

    #[test]
    fn table_reads_pair_row_then_mod_default_then_engine_default() {
        let registry = factions()
            .with_friendly_fire(
                [pair(
                    "raiders",
                    "raiders",
                    FriendlyFireRowDescriptor::damage(1.0),
                )],
                &FriendlyFireDefaultsDescriptor {
                    same_faction: None,
                    cross_faction: Some(FriendlyFireRowDescriptor::damage(0.5)),
                },
            )
            .expect("table is valid");
        let drones = registry.index_for_name("drones").unwrap();
        let raiders = registry.index_for_name("raiders").unwrap();
        let live = LiveFriendlyFire::with_empty_overlay(&registry);
        assert_eq!(
            live.verdict(raiders, raiders, None),
            FriendlyFireVerdict::IDENTITY
        );
        assert!(live.verdict(drones, drones, None).is_reduced_to_nothing());
        assert_eq!(live.verdict(drones, raiders, None).damage_scale, 0.5);
        let defaults = LiveFriendlyFire::engine_defaults();
        assert!(
            defaults
                .verdict(raiders, raiders, None)
                .is_reduced_to_nothing()
        );
        assert_eq!(
            defaults.verdict(drones, raiders, None),
            FriendlyFireVerdict::IDENTITY
        );
        assert_eq!(
            LiveFriendlyFire::with_empty_overlay(&FactionRegistry::default())
                .verdict(2.0, 2.0, None),
            defaults.verdict(2.0, 2.0, None)
        );
    }

    #[test]
    fn rows_name_the_reserved_factions() {
        let registry = factions()
            .with_friendly_fire(
                [
                    pair(
                        PLAYER_FACTION_NAME,
                        "drones",
                        FriendlyFireRowDescriptor::damage(0.5),
                    ),
                    pair(
                        "drones",
                        DEFAULT_ENEMY_FACTION_NAME,
                        FriendlyFireRowDescriptor::damage(0.0),
                    ),
                ],
                &FriendlyFireDefaultsDescriptor::default(),
            )
            .expect("reserved names resolve");
        let drones = registry.index_for_name("drones").unwrap();
        let live = LiveFriendlyFire::with_empty_overlay(&registry);
        assert_eq!(
            live.verdict(PLAYER_FACTION_INDEX, drones, None)
                .damage_scale,
            0.5
        );
        assert!(
            live.verdict(drones, DEFAULT_ENEMY_FACTION_INDEX, None)
                .is_reduced_to_nothing()
        );
        assert_eq!(registry.index_for_name(PLAYER_FACTION_NAME), None);
        assert_eq!(registry.resolve_name("@postretro.other"), None);
    }

    #[test]
    fn table_refuses_undeclared_factions_and_duplicate_pairs() {
        let undeclared = factions()
            .with_friendly_fire(
                [pair(
                    "drones",
                    "ghosts",
                    FriendlyFireRowDescriptor::damage(1.0),
                )],
                &FriendlyFireDefaultsDescriptor::default(),
            )
            .unwrap_err();
        assert!(undeclared.contains("`ghosts`"), "{undeclared}");
        let duplicate = factions()
            .with_friendly_fire(
                [
                    pair("drones", "raiders", FriendlyFireRowDescriptor::damage(1.0)),
                    pair("drones", "raiders", FriendlyFireRowDescriptor::damage(0.0)),
                ],
                &FriendlyFireDefaultsDescriptor::default(),
            )
            .unwrap_err();
        assert!(duplicate.starts_with("duplicate"), "{duplicate}");
        let bad_default = factions()
            .with_friendly_fire(
                Vec::<FriendlyFireDescriptor>::new(),
                &FriendlyFireDefaultsDescriptor {
                    same_faction: Some(FriendlyFireRowDescriptor::damage(-1.0)),
                    cross_faction: None,
                },
            )
            .unwrap_err();
        assert!(bad_default.contains("sameFaction"), "{bad_default}");
    }

    #[test]
    fn table_refuses_a_dispatch_list_over_the_live_cap() {
        let listing = |count: usize| FriendlyFireRowDescriptor {
            dispatch: Some(FriendlyFireDispatch::Types(
                (0..count).map(|index| format!("t{index}")).collect(),
            )),
            ..FriendlyFireRowDescriptor::damage(0.0)
        };
        factions()
            .with_friendly_fire(
                [pair(
                    "drones",
                    "raiders",
                    listing(MAX_FRIENDLY_FIRE_DISPATCH_TYPES),
                )],
                &FriendlyFireDefaultsDescriptor::default(),
            )
            .expect("a list at the cap loads");
        let long = factions()
            .with_friendly_fire(
                [pair(
                    "drones",
                    "raiders",
                    listing(MAX_FRIENDLY_FIRE_DISPATCH_TYPES + 1),
                )],
                &FriendlyFireDefaultsDescriptor::default(),
            )
            .unwrap_err();
        assert!(
            long.starts_with("friendly-fire row from `drones` to `raiders`: `dispatch` lists 257"),
            "{long}"
        );
        let long_default = factions()
            .with_friendly_fire(
                Vec::<FriendlyFireDescriptor>::new(),
                &FriendlyFireDefaultsDescriptor {
                    same_faction: None,
                    cross_faction: Some(listing(MAX_FRIENDLY_FIRE_DISPATCH_TYPES + 1)),
                },
            )
            .unwrap_err();
        assert!(long_default.contains("crossFaction"), "{long_default}");
    }
}
