// The gate a widget's effect passes as it happens: a press that would change the
// game, or asks for what the mod does not register, does nothing, and so does a
// write to a slot the host holds.
// See: context/lib/ui.md §4

use postretro_entities::PressSource;
use postretro_foundation::asks::PressTarget;
use postretro_scripting_core::ui::press_rules::{
    PressRules, SharedSlotWrites, SlotOwner, commit_sources, live_slot_owner,
};
use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::tree::FocusRectOwner;

use crate::App;
use crate::session::role_state::SessionRole;

/// How an error names a widget of `owner`'s tree.
pub(crate) fn widget_in_tree(kind: &str, id: &str, owner: Option<&FocusRectOwner>) -> String {
    match owner {
        Some(owner) => format!("{kind} `{id}` of tree `{}`", owner.name),
        None => format!("{kind} `{id}`"),
    }
}

impl App {
    /// A shared slot is a game option at the frontend, a backdrop level included,
    /// and the host's everywhere else.
    pub(crate) fn shared_slot_writes(&self) -> SharedSlotWrites {
        if self.at_frontend() && self.session_role() != SessionRole::Client {
            SharedSlotWrites::Allowed
        } else {
            SharedSlotWrites::Refused
        }
    }

    /// Whether the focused button's press may not run, having logged why.
    pub(crate) fn button_press_is_refused(&self, id: &str, on_press: &PressTarget) -> bool {
        let owner = self
            .session
            .as_ref()
            .and_then(|session| session.ui_focus_rects.as_ref())
            .and_then(|rects| rects.owner.as_ref());
        let whole_mod = owner.is_some_and(|owner| owner.tier == ScopeTier::Mod);
        let source = PressSource {
            control: widget_in_tree("button", id, owner),
            target: on_press.clone(),
        };
        self.press_is_refused(&source, whole_mod)
    }

    /// Whether the top dialog's `onCommit` may not run, having logged why.
    pub(crate) fn commit_is_refused(&self, dialog: &str, on_commit: &PressTarget) -> bool {
        let source = PressSource {
            control: format!("`onCommit` of dialog `{dialog}`"),
            target: on_commit.clone(),
        };
        let whole_mod = self.session.as_ref().is_some_and(|session| {
            let registry = session.scripting.script_ctx.data_registry.borrow();
            let own = registry.global_reactions.iter();
            commit_sources(own.map(|scoped| &scoped.reaction))
                .iter()
                .any(|commit| commit.target == *on_commit)
        });
        self.press_is_refused(&source, whole_mod)
    }

    /// `whole_mod` says the mod itself made this press. Its load judged it over
    /// every reaction the mod has, so one at fault stays dead where a level does
    /// not compose the reaction.
    fn press_is_refused(&self, source: &PressSource, whole_mod: bool) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let script_ctx = &session.scripting.script_ctx;
        let registry = script_ctx.data_registry.borrow();
        let slots = script_ctx.slot_table.borrow();
        let owner = |slot: &str| live_slot_owner(&slots, slot);
        let mut faults = PressRules::new(&registry.reactions, owner)
            .answering(registry.asks())
            .faults([source], self.shared_slot_writes());
        if faults.is_empty() && whole_mod {
            let own = registry.global_reactions.iter();
            faults = PressRules::new(own.map(|scoped| &scoped.reaction), owner)
                .answering(registry.asks())
                .faults([source], SharedSlotWrites::Allowed);
        }
        for fault in &faults {
            log::error!("[UI] a press did nothing: {fault}");
        }
        !faults.is_empty()
    }

    /// Why a slider or text field may not write `slot` now, or `None`.
    pub(crate) fn widget_write_refusal(&self, slot: &str) -> Option<String> {
        let session = self.session.as_ref()?;
        let owner = live_slot_owner(&session.scripting.script_ctx.slot_table.borrow(), slot);
        SlotOwner::refusal(owner, slot, self.shared_slot_writes())
    }
}
