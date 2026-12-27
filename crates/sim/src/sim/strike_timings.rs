// The strike timing table a mod commit installs: every weapon's strikes, which
// the host's weapons run on and the run dump prints.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_entities::ScriptCtx;
use postretro_foundation::StrikeTimings;

/// Resolve every active weapon descriptor's strikes and install the table,
/// replacing any earlier one. A running swing whose strike changed is cut.
pub fn install_strike_timings(ctx: &ScriptCtx) {
    let mut table = StrikeTimings::default();
    for descriptor in &ctx.data_registry.borrow().entities {
        if let (Some(name), Some(weapon)) = (&descriptor.canonical_name, &descriptor.weapon) {
            table.add_weapon(name, weapon);
        }
    }
    ctx.registry
        .borrow_mut()
        .set_strike_timings(table, ctx.owner_slot_writes_enabled.clone());
}
