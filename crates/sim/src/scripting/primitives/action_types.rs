//! Author-facing descriptor type registration.
//! See: context/lib/scripting.md §2 and §7.

use postretro_scripting_core::primitives_registry::PrimitiveRegistry;

pub(super) fn register_actionverb(registry: &mut PrimitiveRegistry) {
    registry
        .register_type("ActionVerb")
        .doc("What a behavior activity does besides moving. Omit the key for an activity with no action.")
        .field("attack", "Attack", "The attack handle, from `defineAttack`, that this activity fires. The behavior has every attack its actions, marks and rows reference, unless its `attacks` list says otherwise.")
        .field("at?", "String", "Names a clip event, matching `[A-Za-z_][A-Za-z0-9_]*`. The attack fires on the tick the activity's clip reaches it, once per entry, instead of on entry. Only an activity's own action may carry it; a selector row's rejects at load. It implies the attack's turn mark, as `attackTurn` would.")
        .finish();
}
