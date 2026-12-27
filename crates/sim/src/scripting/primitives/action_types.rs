//! Author-facing own-action vocabulary; the native serde schema is closed.
//! See: context/lib/scripting.md §2 and §7.
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

pub(super) fn register_actionverb(registry: &mut PrimitiveRegistry) {
    registry.register_type("ActionVerb")
        .doc("An attack handle or a carried weapon to wield. `attack` is an attack handle; the behavior has every attack its actions, marks and rows reference, unless its `attacks` list says otherwise. `wield` is a carried weapon to switch to; it belongs only to an activity's own action and never implies a turn, and it defaults to the `swap` clip event (a silent timer fallback when the clip has none). `at` names a clip event, matching `[A-Za-z_][A-Za-z0-9_]*`; a selector row's `at` rejects at load. On an attack, `at` takes one event or a list of them, the attack fires on the tick the activity's clip reaches each, once per entry, instead of on entry, and `at` implies its turn mark. On a `wield`, the switch still starts on entry and `at` names the clip event that swaps the hand.")
        .alias(
            "{ attack: Attack; wield?: never; at?: string | readonly string[] } | { wield: WeaponEntityDescriptor; attack?: never; at?: string }",
            "{ attack: Attack, wield: nil?, at: (string | {string})? } | { wield: WeaponEntityDescriptor, attack: nil?, at: string? }",
        ).finish();
}
