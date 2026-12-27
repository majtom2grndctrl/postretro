// The strike timing table a mod commit installs: every weapon's strikes and
// every NPC attack's, which the host's weapons run on and the run dump prints.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_entities::ScriptCtx;
use postretro_foundation::{StrikeTimings, built_in_weapon_name};

/// Resolve the strikes of every active weapon and attack and install the table,
/// replacing any earlier one. A running swing whose strike changed is cut.
pub fn install_strike_timings(ctx: &ScriptCtx) {
    let mut table = StrikeTimings::default();
    for descriptor in &ctx.data_registry.borrow().entities {
        let Some(name) = &descriptor.canonical_name else {
            continue;
        };
        if let Some(weapon) = &descriptor.weapon {
            table.add_weapon(name, weapon);
        }
        for (attack_name, attack) in descriptor.behavior.iter().flat_map(|graph| &graph.attacks) {
            if let Some(weapon) = attack.built_in_weapon() {
                table.add_weapon(&built_in_weapon_name(name, attack_name), &weapon);
            }
        }
    }
    ctx.registry
        .borrow_mut()
        .set_strike_timings(table, ctx.owner_slot_writes_enabled.clone());
}
