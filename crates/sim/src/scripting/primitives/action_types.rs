//! Author-facing own-action vocabulary; the native serde schema is closed.
//! See: context/lib/scripting.md §2 and §7.
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

pub(super) fn register_actionverb(registry: &mut PrimitiveRegistry) {
    registry.register_type("ActionVerb")
        .doc("An attack handle or a carried weapon to wield. Wield belongs only to an activity's own action and never implies a turn. Optional at names a clip event; Wield defaults to swap (silent timer fallback when absent from the clip).")
        .alias(
            "{ attack: Attack; wield?: never; at?: string } | { wield: WeaponEntityDescriptor; attack?: never; at?: string }",
            "{ attack: Attack, wield: nil?, at: string? } | { wield: WeaponEntityDescriptor, attack: nil?, at: string? }",
        ).finish();
}
