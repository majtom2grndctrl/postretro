// What the installed level makes of every press: the level script's own buttons
// and dialog commits, and the mod's again over the reactions composed here. And
// what would ask for something here with no press.
// See: context/lib/ui.md §4

use postretro_entities::{PressSource, ScriptCtx};
use postretro_scripting_core::ui::misplaced_asks::{event_firings, level_firings, misplaced_asks};
use postretro_scripting_core::ui::press_rules::{
    PressRules, SharedSlotWrites, button_sources, commit_sources, live_slot_owner, refusal_message,
};
use postretro_ui::modal_stack::{ModalStack, ScopeTier};

/// Log one error over every button and `onCommit` that may not run what its
/// press would in this level, and every `fire` that would ask for something where
/// nobody pressed. Such a press does nothing here (`app::press_gate`), while its
/// reactions still run from whatever else fires them; such a `fire` is passed
/// over, while the steps around it run.
pub(super) fn report_level_press_faults(
    script_ctx: &ScriptCtx,
    modal_stack: &ModalStack,
    frontend_backdrop: bool,
) {
    let buttons = |tier| -> Vec<PressSource> {
        modal_stack
            .resolved_trees_in(tier)
            .into_iter()
            .flat_map(|(name, tree)| button_sources(name, tree))
            .collect()
    };
    let mut registry = script_ctx.data_registry.borrow_mut();
    let mut level = buttons(ScopeTier::Level);
    level.extend(commit_sources(registry.level_reactions()));
    let mut from_mod = buttons(ScopeTier::Mod);
    from_mod.extend(
        commit_sources(&registry.reactions)
            .into_iter()
            .filter(|source| !level.contains(source)),
    );

    let slots = script_ctx.slot_table.borrow();
    let rules = PressRules::new(&registry.reactions, |slot: &str| {
        live_slot_owner(&slots, slot)
    })
    .answering(registry.asks());
    let in_this_level = if frontend_backdrop {
        SharedSlotWrites::Allowed
    } else {
        SharedSlotWrites::Refused
    };
    let mut faults = rules.faults(&level, in_this_level);
    // A mod's menu may open at the frontend too, so a shared slot waits for the
    // press.
    faults.extend(rules.faults(&from_mod, SharedSlotWrites::Allowed));
    let firings = level_firings(&registry, &script_ctx.registry.borrow());
    let player_events = registry.player_events.iter();
    let active = event_firings(
        &registry.trigger_events,
        player_events.map(|composed| &composed.descriptor),
        &registry.crossings,
        &registry.npc_events,
    );
    let misplaced = misplaced_asks(&rules, &[active, firings.clone()].concat());
    drop(rules);
    if let Some(message) = refusal_message(&faults, &misplaced) {
        log::error!("[UI] {message}; in this level it does nothing");
    }
    registry.set_level_presses(level, firings);
}
