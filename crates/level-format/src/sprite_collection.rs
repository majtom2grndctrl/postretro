// Sprite collections: the frames of one folder, and the content address the
// compiler bakes them under and the runtime reads them back by.
// See: context/lib/resource_management.md §1.3

mod folders;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::PathBuf;

pub use folders::{
    SpriteNameFault, SpriteRootListing, canonical_sprite_name, find_sprite_collection,
    is_loose_sprite, list_sprite_root, sprite_name_fault,
};

/// A sprite-collection image slot.
///
/// The diffuse frames of `gore/blood_drop` are `blood_drop_NN.png`; companion
/// slots append their suffix after the numeric frame index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteSlot {
    Diffuse,
    Spec,
    Normal,
}

impl SpriteSlot {
    const fn tag(self) -> u8 {
        match self {
            Self::Diffuse => 0x00,
            Self::Spec => 0x01,
            Self::Normal => 0x02,
        }
    }

    const fn mask_bit(self) -> u8 {
        match self {
            Self::Diffuse => 0b001,
            Self::Spec => 0b010,
            Self::Normal => 0b100,
        }
    }

    const fn stem_suffix(self) -> &'static str {
        match self {
            Self::Diffuse => "",
            Self::Spec => "_spec",
            Self::Normal => "_normal",
        }
    }
}

const SPRITE_COLLECTION_DOMAIN_TAG: u8 = 0xff;

/// Two paths whose names differ by letter case alone. The first in byte order
/// is the one used, on every machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseClash {
    pub used: PathBuf,
    pub ignored: PathBuf,
}

/// One folder of sprite frames, by slot. Holds at least one diffuse frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpriteCollection {
    /// The folder's path under its texture root, as [`canonical_sprite_name`]
    /// spells it.
    pub name: String,
    /// In frame order: by number, then by file name.
    pub diffuse: Vec<PathBuf>,
    pub spec: Vec<PathBuf>,
    pub normal: Vec<PathBuf>,
    /// Frame files passed over for one of the same name.
    pub clashes: Vec<CaseClash>,
}

impl SpriteCollection {
    /// Content address of the collection's baked file, from its PNGs as they
    /// are now.
    pub fn filename_key(&self) -> [u8; 32] {
        // A file that vanishes after the scan still counts as a frame, so the
        // key misses the bake instead of naming a shorter one.
        let read = |paths: &[PathBuf]| -> Vec<Vec<u8>> {
            paths
                .iter()
                .map(|path| fs::read(path).unwrap_or_default())
                .collect()
        };
        let diffuse = read(&self.diffuse);
        let spec = read(&self.spec);
        let normal = read(&self.normal);
        sprite_collection_key_from_frame_bytes(&slices(&diffuse), &slices(&spec), &slices(&normal))
    }
}

fn slices(frames: &[Vec<u8>]) -> Vec<&[u8]> {
    frames.iter().map(Vec::as_slice).collect()
}

/// Computes a sprite collection key from one exact source-byte snapshot.
///
/// The hash stream has a sprite-only domain byte, followed by the present-slot
/// mask and each present slot in diffuse/spec/normal order. Every slot carries
/// its tag and frame count before its raw PNG bytes, making slot boundaries and
/// frame order part of the address.
///
/// Callers that also decode or bake the frames can retain the bytes they read
/// and pass them here, preventing a second filesystem read from naming output
/// for a different source version.
pub fn sprite_collection_key_from_frame_bytes(
    diffuse_frames: &[&[u8]],
    spec_frames: &[&[u8]],
    normal_frames: &[&[u8]],
) -> [u8; 32] {
    let slots = [
        (SpriteSlot::Diffuse, diffuse_frames),
        (SpriteSlot::Spec, spec_frames),
        (SpriteSlot::Normal, normal_frames),
    ];
    let mask = slots.iter().fold(0u8, |mask, (slot, frames)| {
        if frames.is_empty() {
            mask
        } else {
            mask | slot.mask_bit()
        }
    });

    let mut hasher = blake3::Hasher::new();
    hasher.update(&[SPRITE_COLLECTION_DOMAIN_TAG, mask]);
    for (slot, frames) in slots {
        if frames.is_empty() {
            continue;
        }

        hasher.update(&[slot.tag()]);
        hasher.update(&(frames.len() as u32).to_le_bytes());
        for bytes in frames {
            hasher.update(bytes);
        }
    }
    *hasher.finalize().as_bytes()
}
