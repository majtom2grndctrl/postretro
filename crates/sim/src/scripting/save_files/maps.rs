// What a run remembers of its maps: the points whose items are gone and the
// weapons left on the floor, by names and authored positions.
// See: context/lib/networking.md §Session-state ledger · context/lib/items.md §6

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::scripting::state_persistence::{decode_player_claim_id, encode_player_claim_id};
use postretro_net::wire::PlayerClaimId;

/// One map of the run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapRecord {
    pub catalog_id: String,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "readable_entries"
    )]
    pub emptied_points: Vec<EmptiedPointRecord>,
    /// The one dropped longest ago first.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "readable_entries"
    )]
    pub dropped_weapons: Vec<DroppedWeaponRecord>,
}

/// A place whose item is gone: an item point, or where the map put an enemy
/// that somebody holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmptiedPointRecord {
    pub item: String,
    /// Where the map put it. An edit elsewhere in the map leaves it alone.
    pub position: [f32; 3],
    /// Who took one, where everybody may. Empty where the first taker has it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takers: Vec<TakerRecord>,
    /// The take outlasts the level: a fresh start of the map keeps it. Written
    /// beside the take, for a fresh start saves before it has read the map.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_taken: bool,
}

/// Who took an item or dropped a weapon, by what a later session knows them by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TakerRecord {
    /// A character's id, as 32 hex characters.
    Character(#[serde(serialize_with = "write_id", deserialize_with = "read_id")] [u8; 16]),
}

/// A weapon that lies where a player dropped it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DroppedWeaponRecord {
    pub item: String,
    pub position: [f32; 3],
    /// A rotation, as `[x, y, z, w]`.
    pub facing: [f32; 4],
    #[serde(default)]
    pub magazine: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Present when only they may see it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropper: Option<TakerRecord>,
}

impl MapRecord {
    pub fn is_empty(&self) -> bool {
        self.emptied_points.is_empty() && self.dropped_weapons.is_empty()
    }
}

/// The `maps` section as a file holds it.
#[derive(Deserialize)]
#[serde(transparent)]
pub(super) struct MapsSection(
    #[serde(deserialize_with = "readable_entries")] pub(super) Vec<MapRecord>,
);

/// The list's entries, without those this build cannot read: one bad entry must
/// not cost the player the run.
fn readable_entries<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let entries = Vec::<serde_json::Value>::deserialize(deserializer)?;
    let readable = entries
        .into_iter()
        .filter_map(|entry| match serde_json::from_value(entry) {
            Ok(entry) => Some(entry),
            Err(error) => {
                log::warn!(
                    "[State] dropping a taken or dropped item the run save garbles: {error}"
                );
                None
            }
        });
    Ok(readable.collect())
}

fn write_id<S: Serializer>(id: &[u8; 16], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&encode_player_claim_id(&PlayerClaimId(*id)))
}

fn read_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 16], D::Error> {
    let id = String::deserialize(deserializer)?;
    decode_player_claim_id(&id)
        .map(|claim| claim.0)
        .ok_or_else(|| serde::de::Error::custom("not a character id"))
}
