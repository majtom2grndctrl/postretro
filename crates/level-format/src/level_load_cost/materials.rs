//! Texture bundles, for world faces and for models: every baked mip of each
//! slot, and the placeholder of each slot a bundle lacks.

use std::collections::HashMap;

use super::LoadAssets;
use crate::prm::PrmFile;
use crate::prm_accounting::{MaterialBytes, SLOT_COUNT, SlotBytes};
use crate::texture_cache_keys::TextureCacheKeysSection;
use crate::texture_names::TextureNamesSection;

/// A material's uniform, one for each world texture and each distinct model
/// material.
pub const MATERIAL_UNIFORM_BYTES: u64 = 32;
/// What binds in place of an absent diffuse (a 64×64 checkerboard), specular,
/// normal and emissive slot.
pub const PLACEHOLDER_SLOT_BYTES: [u64; SLOT_COUNT] = [64 * 64 * 4, 1, 4, 4];

/// The key of a texture with no source image, which reads no file.
const NO_SOURCE_KEY: [u8; 32] = [0; 32];

/// Bundle prices by key, so a bundle many materials name is read once. Each
/// material that names it still uploads its own copy.
#[derive(Default)]
pub(super) struct MaterialPrices {
    bundles: HashMap<[u8; 32], u64>,
}

impl MaterialPrices {
    pub(super) fn bundle_bytes(&mut self, key: &[u8; 32], assets: &mut dyn LoadAssets) -> u64 {
        if *key == NO_SOURCE_KEY {
            return placeholder_bytes();
        }
        *self.bundles.entry(*key).or_insert_with(|| {
            assets
                .material_sidecar(key)
                .and_then(|bytes| sidecar_bytes(&bytes))
                .unwrap_or_else(placeholder_bytes)
        })
    }
}

fn placeholder_bytes() -> u64 {
    PLACEHOLDER_SLOT_BYTES.iter().sum()
}

/// `None` for a file the runtime refuses whole: an unreadable header, or
/// layers, which only sprite sheets have.
fn sidecar_bytes(bytes: &[u8]) -> Option<u64> {
    let (header, slots) = PrmFile::from_bytes_partial(bytes);
    let header = header.ok().filter(|header| header.layer_count == 1)?;
    let material = MaterialBytes::from_parsed_slots(&slots, header.layer_count);
    Some(
        (0_u8..)
            .zip(PLACEHOLDER_SLOT_BYTES)
            .map(|(slot, placeholder)| {
                material
                    .slot(slot)
                    .map_or(placeholder, SlotBytes::total_bytes)
            })
            .sum(),
    )
}

/// Every world texture, named twice and uploaded twice included. A level that
/// names none binds one placeholder material.
pub(super) fn world_bytes(
    names: Option<&TextureNamesSection>,
    keys: Option<&TextureCacheKeysSection>,
    materials: &mut MaterialPrices,
    assets: &mut dyn LoadAssets,
) -> u64 {
    let count = names.map_or(0, |names| names.names.len()).max(1);
    let keys = keys.map(|keys| keys.keys.as_slice()).unwrap_or_default();
    (0..count)
        .map(|index| {
            let key = keys.get(index).unwrap_or(&NO_SOURCE_KEY);
            materials.bundle_bytes(key, assets) + MATERIAL_UNIFORM_BYTES
        })
        .sum()
}
