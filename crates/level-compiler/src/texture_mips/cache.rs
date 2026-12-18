use postretro_level_format::prm::{PrmHeader, PrmReadError, PrmSlot, PrmSlots};

// The bundle key recipe lives in `postretro-level-format`, so the compiler, the
// CLI and the model loader derive one address.
pub(super) use postretro_level_format::bundle_key::{
    BundleSources, bundle_hash_for, filename_key_for,
};

/// The `slot_mask` bit each wire-order slot index declares itself with.
pub(super) const SLOT_MASK_BITS: [PrmSlots; 4] = [
    PrmSlots::DIFFUSE,
    PrmSlots::SPECULAR,
    PrmSlots::NORMAL,
    PrmSlots::EMISSIVE,
];

pub(super) fn cache_entry_has_valid_declared_slots(
    header: &PrmHeader,
    slots: &[Result<PrmSlot, PrmReadError>; 4],
) -> bool {
    SLOT_MASK_BITS
        .iter()
        .enumerate()
        .all(|(index, slot)| !header.slot_mask.contains(*slot) || slots[index].is_ok())
}

/// Whether a stored sidecar serves a bundle: one layer, the bundle's hash in
/// its header, and every slot it declares parsing.
pub(super) fn stored_sidecar_matches(
    header: &PrmHeader,
    slots: &[Result<PrmSlot, PrmReadError>; 4],
    bundle_hash: &[u8; 32],
) -> bool {
    header.layer_count == 1
        && header.bundle_hash == *bundle_hash
        && cache_entry_has_valid_declared_slots(header, slots)
}
