// A list on the wire that can hold no more than one entry for each weapon slot.
// See: context/lib/networking.md §What gates, and what replicates instead

use std::fmt;
use std::marker::PhantomData;

use postretro_entities::components::inventory::WIELDABLE_SLOT_CAPACITY;
use serde::de::{Deserialize, Deserializer, Error, SeqAccess, Visitor};

/// Decode a list of at most one entry for each weapon slot. The first one past
/// the last slot ends the decode, so a longer list costs no memory.
pub fn deserialize_slot_list<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct SlotList<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for SlotList<T> {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "at most {WIELDABLE_SLOT_CAPACITY} weapon rows")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let mut list = Vec::new();
            while let Some(entry) = seq.next_element()? {
                if list.len() == WIELDABLE_SLOT_CAPACITY {
                    return Err(A::Error::invalid_length(list.len() + 1, &self));
                }
                list.push(entry);
            }
            Ok(list)
        }
    }

    deserializer.deserialize_seq(SlotList(PhantomData))
}
