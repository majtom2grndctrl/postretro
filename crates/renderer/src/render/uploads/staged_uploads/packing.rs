// Byte packing for staged writes: f16 halves into words, texture rows at the copy pitch.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads)

use super::*;

/// Append f16 halves packed two per little-endian word, the low half first;
/// an odd tail pads its word with zero.
pub(crate) fn append_f16_words(bytes: &mut Vec<u8>, halves: &[u16]) {
    if cfg!(target_endian = "little") {
        bytes.extend_from_slice(bytemuck::cast_slice(halves));
    } else {
        bytes.extend(halves.iter().flat_map(|half| half.to_le_bytes()));
    }
    if halves.len() % 2 == 1 {
        bytes.extend_from_slice(&[0, 0]);
    }
}

/// Append `rows` tightly packed rows of `row_bytes` to `staging`, each padded
/// to the buffer-to-texture row alignment and starting on an aligned offset.
/// Returns the region's start offset and padded row pitch.
pub(super) fn stage_texture_rows(
    staging: &mut Vec<u8>,
    data: &[u8],
    row_bytes: usize,
    rows: usize,
) -> Result<(usize, usize), UploadError> {
    if row_bytes == 0 || rows == 0 || row_bytes.checked_mul(rows) != Some(data.len()) {
        return Err(UploadError::TexturePayload);
    }
    let padded_row = row_bytes.next_multiple_of(TEXTURE_ROW_ALIGNMENT);
    let start = staging.len().next_multiple_of(TEXTURE_ROW_ALIGNMENT);
    let end = padded_row
        .checked_mul(rows)
        .and_then(|bytes| bytes.checked_add(start))
        .ok_or(UploadError::Bounds)?;
    staging.resize(start, 0);
    staging.reserve(end - start);
    for row in data.chunks_exact(row_bytes) {
        staging.extend_from_slice(row);
        staging.resize(staging.len() + padded_row - row_bytes, 0);
    }
    Ok((start, padded_row))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f16_halves_pack_low_half_first_and_pad_an_odd_tail() {
        let mut bytes = Vec::new();
        append_f16_words(&mut bytes, &[0x0201, 0x0403, 0x0605]);
        assert_eq!(bytes, [1, 2, 3, 4, 5, 6, 0, 0]);
    }

    #[test]
    fn texture_rows_start_aligned_and_pad_each_row_to_the_copy_pitch() {
        let mut staging = vec![7u8; 12];
        let data: Vec<u8> = (0..64).collect();
        let (start, pitch) = stage_texture_rows(&mut staging, &data, 32, 2).unwrap();
        assert_eq!((start, pitch), (256, 256));
        assert_eq!(staging.len(), 256 + 512);
        assert!(staging[12..256].iter().all(|&byte| byte == 0));
        assert_eq!(&staging[256..288], &data[..32]);
        assert!(staging[288..512].iter().all(|&byte| byte == 0));
        assert_eq!(&staging[512..544], &data[32..]);
    }

    #[test]
    fn texture_rows_keep_an_already_aligned_pitch_tight() {
        let mut staging = Vec::new();
        let data = vec![1u8; 512 * 3];
        let (start, pitch) = stage_texture_rows(&mut staging, &data, 512, 3).unwrap();
        assert_eq!((start, pitch), (0, 512));
        assert_eq!(staging, data);
    }

    #[test]
    fn texture_rows_reject_a_payload_that_does_not_fill_its_rows() {
        let mut staging = Vec::new();
        assert!(stage_texture_rows(&mut staging, &[0; 63], 32, 2).is_err());
        assert!(stage_texture_rows(&mut staging, &[], 0, 0).is_err());
        assert!(staging.is_empty());
    }
}
