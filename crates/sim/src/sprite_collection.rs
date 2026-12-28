//! Sprite collection identity and draw-contract keys.
//! See: context/lib/rendering_pipeline.md §7.4

pub const DEFAULT_SPRITE_SPECULAR_INTENSITY: f32 = 2.0;
pub const DEFAULT_SPRITE_SPECULAR_EXPONENT: f32 = 4.0;

/// Derive the render registration key for an asset and its unnormalized draw
/// contract.
///
/// The asset stays at the beginning for useful diagnostics. Every float is
/// represented by its exact IEEE-754 bit pattern, while `None` has a distinct
/// spelling, so this is injective over the inputs rather than merely
/// collision-resistant. In particular, do not replace this with a hash or a
/// display-formatted decimal value: either would permit distinct contracts to
/// share a render collection.
pub fn derive_collection_id(asset: &str, frame_duration_ms: Option<f32>, emissive: f32) -> String {
    let cadence = frame_duration_ms.map_or_else(
        || "none".to_owned(),
        |ms| format!("bits:{:08X}", ms.to_bits()),
    );
    format!(
        "{asset}|sprite-collection-v1|frame_duration_ms={cadence}|emissive=bits:{:08X}",
        emissive.to_bits(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_id_tells_apart_every_contract_that_differs_by_a_bit() {
        let contract = |asset: &str, cadence: Option<u32>, emissive: u32| {
            derive_collection_id(asset, cadence.map(f32::from_bits), f32::from_bits(emissive))
        };
        // Raw bits: signed zeros and NaN payloads are contracts of their own.
        let contracts = [
            ("sprites/shared.png", Some(0x4248_0000), 0x4000_0000),
            ("sprites/other.png", Some(0x4248_0000), 0x4000_0000),
            ("sprites/shared.png", Some(0x4248_0001), 0x4000_0000),
            ("sprites/shared.png", Some(0x4248_0000), 0x4000_0001),
            ("sprites/shared.png", None, 0x4000_0000),
            ("sprites/shared.png", Some(0), 0x4000_0000),
            ("sprites/shared.png", Some(0x8000_0000), 0x4000_0000),
            ("sprites/shared.png", None, 0),
            ("sprites/shared.png", None, 0x8000_0000),
            ("sprites/shared.png", None, 0x7FC0_0123),
            ("sprites/shared.png", None, 0x7FC0_0124),
        ];
        for (index, &(asset, cadence, emissive)) in contracts.iter().enumerate() {
            let id = contract(asset, cadence, emissive);
            assert!(id.starts_with(&format!("{asset}|")));
            assert_eq!(id, contract(asset, cadence, emissive));
            for &(asset, cadence, emissive) in &contracts[index + 1..] {
                assert_ne!(id, contract(asset, cadence, emissive));
            }
        }
    }
}
