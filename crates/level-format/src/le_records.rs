// Batched little-endian record writes for sections that stream through `io::Write`.
// See: context/lib/build_pipeline.md §Build Cache (Key inputs)

use std::io::{self, Write};

/// Records one batch encodes on the stack before a single `write_all`.
const BATCH_RECORDS: usize = 512;

/// Write each of `items` as the `N` bytes `encode` gives it, in order. Records
/// pass through a stack batch, so a writer sees one large write per batch
/// rather than one per field: a section streamed into a hasher costs what
/// building its bytes would, without the allocation. Encoders build their
/// array whole (`[a[0], a[1], …]`) rather than copying into slices, which
/// keeps the loop cheap under debug assertions.
pub(crate) fn write_records<T, const N: usize>(
    writer: &mut (impl Write + ?Sized),
    items: &[T],
    encode: impl Fn(&T) -> [u8; N],
) -> io::Result<()> {
    let mut batch = [[0u8; N]; BATCH_RECORDS];
    for chunk in items.chunks(BATCH_RECORDS) {
        for (slot, item) in batch.iter_mut().zip(chunk) {
            *slot = encode(item);
        }
        writer.write_all(batch[..chunk.len()].as_flattened())?;
    }
    Ok(())
}

/// `values` as consecutive little-endian `u32`s.
pub(crate) fn write_u32s(writer: &mut (impl Write + ?Sized), values: &[u32]) -> io::Result<()> {
    write_records(writer, values, |value| value.to_le_bytes())
}

/// `values` as consecutive little-endian `f32`s.
pub(crate) fn write_f32s(writer: &mut (impl Write + ?Sized), values: &[f32]) -> io::Result<()> {
    write_records(writer, values, |value| value.to_le_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batched_records_equal_field_by_field_bytes_across_batch_boundaries() {
        // Many batches, the last one short.
        let items: Vec<u32> = (0..10_000).collect();
        let mut batched = Vec::new();
        write_records(&mut batched, &items, |v| {
            let b = v.to_le_bytes();
            [b[0], b[1], b[2]]
        })
        .unwrap();
        let expected: Vec<u8> = items
            .iter()
            .flat_map(|v| v.to_le_bytes()[..3].to_vec())
            .collect();
        assert_eq!(batched, expected);

        let mut words = Vec::new();
        write_u32s(&mut words, &items).unwrap();
        let expected: Vec<u8> = items.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(words, expected);

        let mut empty = Vec::new();
        write_u32s(&mut empty, &[]).unwrap();
        assert!(empty.is_empty());
    }
}
