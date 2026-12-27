//! Reads a `.prm` cache key back from its filename stem.

/// The inverse of [`crate::prm::cache_filename_for_key`], in either case.
/// Anything but 64 hex digits is the zero key, whose texture is the
/// placeholder.
pub fn parse_blake3_key(hex: &str) -> [u8; 32] {
    let mut key = [0u8; 32];
    if hex.len() != 64 {
        return [0u8; 32];
    }

    for (byte, pair) in key.iter_mut().zip(hex.as_bytes().as_chunks::<2>().0.iter()) {
        let [high, low] = pair;
        let (Some(high), Some(low)) = (ascii_hex_nibble(*high), ascii_hex_nibble(*low)) else {
            return [0u8; 32];
        };
        *byte = (high << 4) | low;
    }
    key
}

fn ascii_hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_blake3_key_parses_valid_hex_to_expected_bytes() {
        let hex = (0u8..32).map(|b| format!("{b:02x}")).collect::<String>();
        let result = parse_blake3_key(&hex);
        let expected: [u8; 32] = std::array::from_fn(|i| i as u8);
        assert_eq!(result, expected);
    }

    #[test]
    fn parse_blake3_key_wrong_length_returns_zero_sentinel() {
        assert_eq!(parse_blake3_key(&"a".repeat(63)), [0u8; 32]);
    }

    #[test]
    fn parse_blake3_key_non_hex_chars_return_zero_sentinel() {
        let bad = format!("zz{}", "11".repeat(31));
        assert_eq!(parse_blake3_key(&bad), [0u8; 32]);
    }

    #[test]
    fn parse_blake3_key_non_ascii_input_does_not_panic_and_returns_zero_sentinel() {
        // Each `é` straddles two digit pairs, where slicing the string would panic.
        let non_ascii = format!("1{}1", "é".repeat(31));
        assert_eq!(non_ascii.len(), 64);
        let result = std::panic::catch_unwind(|| parse_blake3_key(&non_ascii));
        assert!(result.is_ok());
        assert_eq!(result.expect("parser must not panic"), [0u8; 32]);
    }

    #[test]
    fn parse_blake3_key_maps_zero_sentinel_to_zero_key() {
        assert_eq!(parse_blake3_key(&"0".repeat(64)), [0u8; 32]);
    }
}
