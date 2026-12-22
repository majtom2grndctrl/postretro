// Live friendly-fire rows in a run save: keyed by faction name, damage types by name.
// See: context/lib/scripting.md §5 (Durable State Store)

use postretro_entities::{
    FriendlyFireDispatch, FriendlyFireRow, FriendlyFireRowDescriptor, FriendlyFireShots,
    FriendlyFireState,
};
use postretro_foundation::defense::DefenseVocabulary;

use super::*;

/// One live row as a save holds it, every default written out. Names, never
/// indices, so a reload that reorders factions or damage types keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersistedFriendlyFireRow {
    pub damage: f32,
    pub knockback: f32,
    pub dispatch: PersistedFriendlyFireDispatch,
    pub shots: PersistedFriendlyFireShots,
}

/// `true`, `false`, or the damage-type names that register.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PersistedFriendlyFireDispatch {
    Every(bool),
    Types(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PersistedFriendlyFireShots {
    Pass,
    Stop,
    Derived,
}

/// Directed rows keyed by from-faction name, then to-faction name.
pub type PersistedFriendlyFire = BTreeMap<String, BTreeMap<String, PersistedFriendlyFireRow>>;

impl From<&FriendlyFireRow> for PersistedFriendlyFireRow {
    fn from(row: &FriendlyFireRow) -> Self {
        Self {
            damage: row.damage(),
            knockback: row.knockback(),
            dispatch: match row.dispatch() {
                FriendlyFireDispatch::All => PersistedFriendlyFireDispatch::Every(true),
                FriendlyFireDispatch::None => PersistedFriendlyFireDispatch::Every(false),
                FriendlyFireDispatch::Types(names) => {
                    PersistedFriendlyFireDispatch::Types(names.clone())
                }
            },
            shots: match row.shots() {
                FriendlyFireShots::Pass => PersistedFriendlyFireShots::Pass,
                FriendlyFireShots::Stop => PersistedFriendlyFireShots::Stop,
                FriendlyFireShots::Derived => PersistedFriendlyFireShots::Derived,
            },
        }
    }
}

impl From<&PersistedFriendlyFireRow> for FriendlyFireRowDescriptor {
    fn from(row: &PersistedFriendlyFireRow) -> Self {
        Self {
            damage: row.damage,
            knockback: Some(row.knockback),
            dispatch: Some(match &row.dispatch {
                PersistedFriendlyFireDispatch::Every(true) => FriendlyFireDispatch::All,
                PersistedFriendlyFireDispatch::Every(false) => FriendlyFireDispatch::None,
                PersistedFriendlyFireDispatch::Types(names) => {
                    FriendlyFireDispatch::Types(names.clone())
                }
            }),
            shots: Some(match row.shots {
                PersistedFriendlyFireShots::Pass => FriendlyFireShots::Pass,
                PersistedFriendlyFireShots::Stop => FriendlyFireShots::Stop,
                PersistedFriendlyFireShots::Derived => FriendlyFireShots::Derived,
            }),
        }
    }
}

/// Collect the live friendly-fire overlay into a save document, keyed by
/// faction name as sentiment is.
pub fn collect_persisted_friendly_fire(
    state: &mut PersistedState,
    friendly_fire: &FriendlyFireState,
    factions: &FactionRegistry,
) -> Vec<String> {
    let mut rows = PersistedFriendlyFire::new();
    let mut warnings = Vec::new();
    for (from, to, row) in friendly_fire.iter() {
        let (Some(from_name), Some(to_name)) =
            (factions.resolved_name(from), factions.resolved_name(to))
        else {
            warnings.push(format!(
                "persistent friendly-fire row from faction index {from} to {to} has no durable faction identity; omitting it"
            ));
            continue;
        };
        rows.entry(from_name.to_owned())
            .or_default()
            .insert(to_name.to_owned(), row.into());
    }
    state.friendly_fire = rows;
    warnings
}

/// Overlay a save's live friendly-fire rows once faction content and the
/// damage vocabulary have committed. A row naming an undeclared faction or
/// `dispatch` type is dropped whole, with one warning; its pair reads the
/// table.
pub fn overlay_persisted_friendly_fire(
    friendly_fire: &mut FriendlyFireState,
    factions: &FactionRegistry,
    defense: &DefenseVocabulary,
    persisted: &PersistedState,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for (from_name, to_rows) in &persisted.friendly_fire {
        for (to_name, row) in to_rows {
            let label = format!("state file friendly-fire row from `{from_name}` to `{to_name}`");
            if let Err(reason) =
                overlay_row(friendly_fire, factions, defense, from_name, to_name, row)
            {
                warnings.push(format!("{label} {reason}; ignoring it"));
            }
        }
    }
    warnings
}

fn overlay_row(
    friendly_fire: &mut FriendlyFireState,
    factions: &FactionRegistry,
    defense: &DefenseVocabulary,
    from_name: &str,
    to_name: &str,
    row: &PersistedFriendlyFireRow,
) -> Result<(), String> {
    let resolve = |name: &str| {
        factions
            .resolve_name(name)
            .ok_or_else(|| format!("references undeclared faction `{name}`"))
    };
    let (from, to) = (resolve(from_name)?, resolve(to_name)?);
    let row = FriendlyFireRow::from_descriptor(&row.into())?;
    if let FriendlyFireDispatch::Types(names) = row.dispatch()
        && let Some(missing) = names.iter().find(|name| defense.type_index(name).is_none())
    {
        return Err(format!(
            "names damage type `{missing}`, which the mod no longer declares"
        ));
    }
    let baseline = factions.friendly_fire_row(from, to);
    friendly_fire
        .set(from, to, row, baseline)
        .map(drop)
        .map_err(|error| format!("is unsupported: {error}"))
}
