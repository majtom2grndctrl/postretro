// Names the key at fault in an error of the JSON a headless run or a capture reads.
// See: context/lib/rendering_pipeline.md §7.8

use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

/// serde names the bad value but not the key it sits under, so put the key in
/// front.
pub(crate) fn named<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    key: &str,
    deserializer: D,
) -> Result<T, D::Error> {
    T::deserialize(deserializer).map_err(|error| D::Error::custom(format_args!("{key}: {error}")))
}
