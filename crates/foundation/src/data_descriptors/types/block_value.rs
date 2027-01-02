// The value of one key of an authored block, with an error that names both.

use serde::de::{DeserializeOwned, Error, MapAccess};

/// The next value of `map`, which stands under `block.key`. `None` for null.
pub(super) fn block_value<'de, T: DeserializeOwned, A: MapAccess<'de>>(
    map: &mut A,
    block: &str,
    key: &str,
    expected: &str,
) -> Result<Option<T>, A::Error> {
    map.next_value::<Option<T>>()
        .map_err(|error| A::Error::custom(format!("`{block}.{key}` must be {expected}: {error}")))
}
