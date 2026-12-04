// A baked light's soft-visibility seed axis, from its content: every probe-point
// bake (ids 27, 35, 41, 45, 47, 48) and the mover probe channel's direct half seed
// a light's emitter samples on it.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use crate::delta_sh_bake::unit_radiance_light;
use crate::delta_sh_cache::encoded_key_light;
use crate::map_data::MapLight;

/// The first eight bytes of a digest of `light` at unit radiance, as a cache
/// key folds it. Colour and intensity are left out, so a light's authored
/// copy and the unit copy a delta bakes share one axis: the mover channel's
/// q and the section it gates trace one sample set, and a tint edit moves no
/// noise. Never a list position: a light added or removed ahead of it in
/// the map moves neither its seed nor its entry. Identical lights share an
/// axis, as identical SH patch layers share one entry.
pub(crate) fn light_seed_axis(light: &MapLight) -> u64 {
    let digest = blake3::hash(&encoded_key_light(&unit_radiance_light(light)));
    let mut axis = [0u8; 8];
    axis.copy_from_slice(&digest.as_bytes()[..8]);
    u64::from_le_bytes(axis)
}
