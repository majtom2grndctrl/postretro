// What a run remembers of its maps: the points whose items are gone and the
// weapons left on the floor, by names and authored positions.
// See: context/lib/networking.md §Session-state ledger · context/lib/items.md §6

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::scripting::state_persistence::{decode_player_claim_id, encode_player_claim_id};
use postretro_foundation::Seat;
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

/// Who took an item or dropped a weapon, by what the next level knows them by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TakerRecord {
    /// A character's id, as 32 hex characters.
    Character(#[serde(serialize_with = "write_id", deserialize_with = "read_id")] [u8; 16]),
    /// A player with no character of their own, for as long as their seat is
    /// kept. No file names one: a later session gives the seat to somebody else.
    #[serde(skip)]
    Seat(Seat),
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

    /// Forget who took or dropped something by `seat` alone.
    pub fn forget_seat(&mut self, seat: Seat) {
        self.forget(|taker| taker == TakerRecord::Seat(seat));
    }

    /// The player known by `seat` is `character`: what they took and dropped is
    /// the character's, beside what it has already.
    pub fn recognize_seat(&mut self, seat: Seat, character: [u8; 16]) {
        let (from, to) = (TakerRecord::Seat(seat), TakerRecord::Character(character));
        for point in &mut self.emptied_points {
            if point.takers.contains(&from) {
                point.takers.retain(|taker| ![from, to].contains(taker));
                point.takers.push(to);
            }
        }
        for weapon in &mut self.dropped_weapons {
            if weapon.dropper == Some(from) {
                weapon.dropper = Some(to);
            }
        }
    }

    fn forget(&mut self, gone: impl Fn(TakerRecord) -> bool) {
        self.emptied_points.retain_mut(|point| {
            let handed_to_each = !point.takers.is_empty();
            point.takers.retain(|&taker| !gone(taker));
            // With nobody left in it, it would say the item is gone for everyone.
            !handed_to_each || !point.takers.is_empty()
        });
        self.dropped_weapons
            .retain(|weapon| !weapon.dropper.is_some_and(&gone));
    }
}

/// [`MapRecord::forget_seat`] in every one of `maps`.
pub fn forget_seat(maps: &mut Vec<MapRecord>, seat: Seat) {
    for map in &mut *maps {
        map.forget_seat(seat);
    }
    maps.retain(|map| !map.is_empty());
}

/// What a file holds of `maps`: all but what is known by a seat.
pub(super) fn for_a_file(maps: &[MapRecord]) -> Vec<MapRecord> {
    let mut maps = maps.to_vec();
    for map in &mut maps {
        map.forget(|taker| matches!(taker, TakerRecord::Seat(_)));
    }
    maps.retain(|map| !map.is_empty());
    maps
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
