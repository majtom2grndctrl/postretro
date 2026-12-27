// The bake's skip classes, packed for the GPU and read back as the shader reads them.
// See: context/lib/resource_management.md §4.9

//! `postretro_sky::skip` holds the rule that classes a tile, and only the bake
//! runs it.

pub use postretro_level_format::sky::{
    SKIP_EMPTY as EMPTY, SKIP_MIXED as MIXED, SKIP_SOLID as SOLID,
};

/// Classes a packed word holds, two bits each.
const PER_WORD: usize = 16;

/// Classes packed for the GPU, first in the low bits.
pub fn packed(classes: &[u8]) -> Vec<u32> {
    classes
        .chunks(PER_WORD)
        .map(|word| {
            word.iter()
                .rev()
                .fold(0, |packed, &class| packed << 2 | u32::from(class))
        })
        .collect()
}

/// The class at `tile`, as the shader reads it.
pub fn class_at(words: &[u32], tile: u32) -> u8 {
    ((words[tile as usize / PER_WORD] >> (tile as usize % PER_WORD * 2)) & 3) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_classes_read_back_in_order() {
        let classes: Vec<u8> = (0..70).map(|tile| (tile * 7 % 3) as u8).collect();
        let words = packed(&classes);
        for (tile, &class) in classes.iter().enumerate() {
            assert_eq!(class_at(&words, tile as u32), class);
        }
    }
}
