// Reads a list in `capture.video`, naming the entry that does not read.
// See: context/lib/rendering_pipeline.md §7.8

use serde::Deserialize;
use serde::de::{Error, SeqAccess};

/// The entries of `list`, which is under `key`.
pub(super) fn entries<'de, A: SeqAccess<'de>, T: Deserialize<'de>>(
    key: &str,
    mut list: A,
) -> Result<Vec<T>, A::Error> {
    let mut entries = Vec::new();
    while let Some(entry) = list
        .next_element()
        .map_err(|error| A::Error::custom(format_args!("{key}[{}]: {error}", entries.len())))?
    {
        entries.push(entry);
    }
    Ok(entries)
}
