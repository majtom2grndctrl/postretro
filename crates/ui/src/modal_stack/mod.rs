// App-side gameplay-UI modal stack + named-tree registry: resolves Goal E's
// `PushTree`/`PopTree` system commands by name into a stack of descriptor trees,
// and exposes an engine push/pop API for pause/dialog. The renderer draws the
// stack bottom→top; the top tree's capture mode drives the input seam + focus.
// Pure CPU — no taffy, no GPU, no input subsystem state mutation (the App reads
// `top_capture_mode` and wires the seam).
//
// The boot splash stays OUTSIDE this stack (boot predates the store and game
// logic the stack assumes); gameplay UI only.
// See: context/lib/ui.md §1

mod registry;

#[cfg(test)]
use super::UiReadSnapshot;
use super::UiTreeEntry;
use super::descriptor::{AnchoredTree, CaptureMode, PressTarget};
use postretro_scripting_core::data_descriptors::RegisteredUiTree;
pub use registry::{ScopeTier, UiTreeRegistry};

/// Opaque identity for one modal-stack push. Clearing and reopening a tree
/// creates a new instance, so an old identity cannot refer to the new push.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModalInstance(u64);

impl ModalInstance {
    /// A stable number for this push, unique for the stack's lifetime.
    pub fn id(self) -> u64 {
        self.0
    }
}

/// One tree currently on the modal stack: its registry name, the descriptor
/// instance pushed, and the optional `onCommit` carried from the `PushTree` that
/// opened it. `on_commit` is carried on the stack entry; the App runs it from the
/// text-entry commit path.
#[derive(Debug, Clone, PartialEq)]
struct StackedTree {
    instance: ModalInstance,
    name: String,
    descriptor: AnchoredTree,
    tier: ScopeTier,
    on_commit: Option<PressTarget>,
    hide_below: bool,
    /// An event opened it ([`ModalStack::push_for_event`]).
    by_event: bool,
}

/// The gameplay-UI modal stack: a registry of named trees plus the live stack of
/// pushed trees (bottom→top). The HUD, when present, is the bottom of the stack;
/// modal trees (pause, dialog) stack above it. The top tree's capture mode is the
/// one the App acts on: capture gates player controls, freezes lower UI, and
/// releases the cursor.
///
/// Push/pop sources:
/// - script commands (`PushTree`/`PopTree`, drained from the system-command queue)
///   resolve a name through the registry (`push_named` / `pop`),
/// - the engine push/pop API (`push` / `pop`) for pause/dialog opened from Rust.
#[derive(Debug, Default)]
pub struct ModalStack {
    registry: UiTreeRegistry,
    stack: Vec<StackedTree>,
    next_instance: u64,
}

impl ModalStack {
    fn new_instance(&mut self) -> ModalInstance {
        self.next_instance = self
            .next_instance
            .checked_add(1)
            .expect("modal instance counter exhausted");
        ModalInstance(self.next_instance)
    }

    pub fn active_instance(&self) -> Option<ModalInstance> {
        self.stack.last().map(|tree| tree.instance)
    }
    /// Replace the descriptor of every pushed instance named `name`, keeping its
    /// instance identity, so an engine panel built from live data updates in
    /// place and keeps its focus.
    pub fn replace_pushed_descriptor(&mut self, name: &str, descriptor: &AnchoredTree) {
        for tree in self.stack.iter_mut().filter(|tree| tree.name == name) {
            tree.descriptor = descriptor.clone();
        }
    }

    /// Whether a pushed instance with this id is still on the stack.
    pub fn contains_instance_id(&self, id: u64) -> bool {
        self.stack.iter().any(|tree| tree.instance.0 == id)
    }
    pub fn contains_instance(&self, instance: ModalInstance) -> bool {
        self.stack.iter().any(|tree| tree.instance == instance)
    }
    pub fn remove_instance(&mut self, instance: ModalInstance) {
        self.stack.retain(|tree| tree.instance != instance);
    }

    pub fn new() -> Self {
        Self::default()
    }

    /// Mutable access to the registry so the boot path can register engine
    /// built-in trees by name.
    pub fn registry_mut(&mut self) -> &mut UiTreeRegistry {
        &mut self.registry
    }

    /// Drain script-authored trees parsed off a manifest result into the registry
    /// at the given scope tier, carrying each entry's `always_on` attribute. It
    /// feeds the trees `ModManifest` / `setupLevel` returned (as `RegisteredUiTree`
    /// envelopes) into the tiered registry at the register→VM-drop lifecycle
    /// point — before the mod-init / data-script VM context drops.
    ///
    /// Mod-scope trees register at `ScopeTier::Mod`; level-scope trees register
    /// at `ScopeTier::Level` and are cleared on unload. A duplicate name follows
    /// the same last-wins behavior and never aborts boot or level load.
    pub fn register_script_trees(
        &mut self,
        trees: impl IntoIterator<Item = RegisteredUiTree>,
        tier: ScopeTier,
    ) {
        for RegisteredUiTree {
            name,
            tree,
            always_on,
            hide_below,
        } in trees
        {
            self.registry
                .register_with_presentation(name, tree, tier, always_on, hide_below);
        }
    }

    pub fn replace_script_tree_tier(
        &mut self,
        trees: impl IntoIterator<Item = RegisteredUiTree>,
        tier: ScopeTier,
    ) {
        self.registry.replace_tier(tier, trees);
    }

    /// Clear a script-authored tier and any live stack entries opened from it.
    /// Used for level unload: the registry fallback may reveal a mod/engine tree
    /// under the same name, but pushed level instances must not survive because
    /// they carry cloned descriptors from the previous level.
    pub fn clear_script_tree_tier(&mut self, tier: ScopeTier) {
        self.registry
            .replace_tier(tier, std::iter::empty::<RegisteredUiTree>());
        self.stack.retain(|entry| entry.tier != tier);
    }

    /// Clear every pushed modal instance while leaving registry tiers and
    /// always-on layers intact. Runtime level starts use this to remove frontend,
    /// pause, death, or dialog surfaces before gameplay takes control.
    pub fn clear_pushed(&mut self) {
        self.stack.clear();
    }

    /// Close every tree an event opened, with all that was opened on top of it.
    /// What lay beneath, a pause menu say, stays.
    pub fn close_opened_by_events(&mut self) {
        let kept = self.stack.iter().take_while(|tree| !tree.by_event).count();
        self.stack.truncate(kept);
    }

    /// The tree `name` resolves to by tier precedence, with that tier.
    pub fn resolve_with_tier(&self, name: &str) -> Option<(ScopeTier, &AnchoredTree)> {
        self.registry.resolve_with_tier(name)
    }

    /// The names `tier` registered a tree under, in no order.
    pub fn tree_names(&self, tier: ScopeTier) -> impl Iterator<Item = &str> {
        self.registry.names_in(tier)
    }

    /// The trees names resolve to in `tier`, each with its name, in name order.
    pub fn resolved_trees_in(&self, tier: ScopeTier) -> Vec<(&str, &AnchoredTree)> {
        self.registry.resolved_in(tier)
    }

    /// Identity of the trees names resolve to. What is derived from them stands
    /// until it changes.
    pub fn trees_generation(&self) -> u64 {
        self.registry.generation()
    }

    /// Every registered name's resolved tree with its tier.
    pub fn resolved_trees(&self) -> impl Iterator<Item = (ScopeTier, &AnchoredTree)> {
        self.registry.resolved_trees()
    }

    /// Read a registered tree by `name`, or `None` if no such name is registered.
    /// Public `&self` read seam onto the registry's tiered resolution: keeps
    /// `UiTreeRegistry::resolve` private to `push_named`'s internal use. The
    /// per-frame compose step pulls the HUD via `always_on_layers` rather than
    /// resolving `HUD_NAME` by hand; production pushes resolve by name through
    /// `push_named`. Only the tiered-resolution tests exercise this accessor.
    pub fn tree(&self, name: &str) -> Option<&AnchoredTree> {
        self.registry.resolve(name)
    }

    /// The always-on base layers for this frame (HUD plus script-registered
    /// always-on overlays), engine-tier first, then mod-tier, then level-tier,
    /// each in a deterministic per-name order. The compose step appends these as
    /// the bottom layers of the per-frame snapshot, with pushed modal entries
    /// (`visible_entries`) on top.
    ///
    /// CAPTURE/FOCUS INVARIANT: these are draw-only base layers — they are NOT on
    /// the pushed modal stack, which is the SOLE source of `top_capture_mode` /
    /// `active_name` / `active_text_entry_target`. So an always-on layer never
    /// captures input or takes focus even if its descriptor declares
    /// `captureMode: capture`; an always-on overlay cannot steal input.
    pub fn always_on_layers(&self) -> Vec<UiTreeEntry> {
        self.registry.always_on_layers()
    }

    /// Resolve a registered tree by `name` and push it (script `PushTree` path).
    /// An unknown name warns and is a no-op — never a panic. `on_commit` is
    /// carried onto the entry so the App can fire it from the text-entry commit
    /// path.
    pub fn push_named(&mut self, name: &str, on_commit: Option<PressTarget>) {
        self.push_registered(name, on_commit, false);
    }

    /// Push a registered tree an event opened, as [`Self::push_named`]. The
    /// event may run again before the player has closed it, so a tree already
    /// up with the same `on_commit` stays as it is.
    pub fn push_for_event(&mut self, name: &str, on_commit: Option<PressTarget>) {
        let up = |tree: &StackedTree| tree.name == name && tree.on_commit == on_commit;
        if self.stack.iter().any(up) {
            log::debug!("[UI] `{name}` is open already; its event opens it once");
            return;
        }
        self.push_registered(name, on_commit, true);
    }

    fn push_registered(&mut self, name: &str, on_commit: Option<PressTarget>, by_event: bool) {
        let Some((tier, descriptor, hide_below)) = self
            .registry
            .resolve_pushable(name)
            .map(|(tier, descriptor, hide_below)| (tier, descriptor.clone(), hide_below))
        else {
            log::warn!(
                "[UI] pushTree('{name}') — no tree registered under that name; ignoring (no panic)"
            );
            return;
        };
        let instance = self.new_instance();
        self.stack.push(StackedTree {
            instance,
            name: name.to_string(),
            descriptor,
            tier,
            on_commit,
            hide_below: hide_below || crate::demo::is_engine_panel(name),
            by_event,
        });
    }

    /// Resolve a registered tree by `name`, force its cloned envelope to capture,
    /// and push it as the top modal. Frontend presentation uses this so both mod
    /// and engine fallback menus suppress gameplay through the existing modal
    /// capture path even if an authored tree omitted `captureMode`.
    pub(crate) fn push_named_capturing(&mut self, name: &str) -> bool {
        let Some((tier, mut descriptor, hide_below)) = self
            .registry
            .resolve_pushable(name)
            .map(|(tier, descriptor, hide_below)| (tier, descriptor.clone(), hide_below))
        else {
            log::warn!("[UI] frontend menu '{name}' is not registered; ignoring (no panic)");
            return false;
        };
        descriptor.capture_mode = CaptureMode::Capture;
        let instance = self.new_instance();
        self.stack.push(StackedTree {
            instance,
            name: name.to_string(),
            descriptor,
            tier,
            on_commit: None,
            hide_below: hide_below || crate::demo::is_engine_panel(name),
            by_event: false,
        });
        true
    }

    /// Replace the pushed stack with one capturing frontend menu. If the mod's
    /// declared menu is absent, use the engine fallback instead so a backdrop
    /// never becomes playable without a capturing modal.
    pub fn replace_with_frontend_menu(
        &mut self,
        preferred_name: &str,
        fallback_name: &str,
    ) -> Option<String> {
        let resolved_name = if self.registry.resolve(preferred_name).is_some() {
            preferred_name
        } else {
            if preferred_name != fallback_name {
                log::warn!(
                    "[UI] frontend menu '{preferred_name}' is not registered; using '{fallback_name}'"
                );
            }
            fallback_name
        };

        self.stack.clear();
        self.push_named_capturing(resolved_name)
            .then(|| resolved_name.to_string())
    }

    /// Engine push API: push a descriptor tree directly (pause/dialog opened from
    /// Rust, not via a registered name). `name` labels the entry for diagnostics.
    /// An engine panel or dialog name hides the layers beneath, as it does
    /// through [`Self::push_named`].
    pub fn push(&mut self, name: impl Into<String>, descriptor: AnchoredTree) {
        let name = name.into();
        let instance = self.new_instance();
        let hide_below = crate::demo::is_engine_panel(&name);
        self.stack.push(StackedTree {
            instance,
            name,
            descriptor,
            tier: ScopeTier::Engine,
            on_commit: None,
            hide_below,
            by_event: false,
        });
    }

    /// Pop the top tree. A pop on an empty stack warns and is a no-op (a script
    /// `closeDialog` with nothing open is a no-op, not a crash).
    pub fn pop(&mut self) {
        if self.stack.pop().is_none() {
            log::warn!("[UI] popTree — modal stack is already empty; ignoring (no panic)");
        }
    }

    /// The TOP tree's capture mode (the one the App acts on). `Passthrough` when
    /// the stack is empty or the top tree declares passthrough (the HUD case), so
    /// gameplay keeps input and the cursor stays captured.
    pub fn top_capture_mode(&self) -> CaptureMode {
        self.stack
            .last()
            .map(|t| t.descriptor.capture_mode)
            .unwrap_or(CaptureMode::Passthrough)
    }

    /// Number of trees on the stack.
    pub fn len(&self) -> usize {
        self.stack.len()
    }

    /// True when no tree is on the stack.
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    /// The registry name of the top (active) tree, or `None` when empty. Only the
    /// top tree is "active"; lower trees are frozen (no focus, no activation). The
    /// App keys the focus engine on this (falling back to the always-on HUD).
    pub fn active_name(&self) -> Option<&str> {
        self.stack.last().map(|t| t.name.as_str())
    }

    /// The scope tier of the top (active) tree, or `None` when empty.
    pub fn active_tier(&self) -> Option<ScopeTier> {
        self.stack.last().map(|t| t.tier)
    }

    /// Whether a pushed instance named `name` is anywhere in the live stack.
    /// Frontend presentation uses this ancestry check while one of its menus is
    /// pushed above the root title tree.
    pub fn contains_pushed(&self, name: &str) -> bool {
        self.stack.iter().any(|tree| tree.name == name)
    }

    /// The TOP tree's `text_entry_target` slot, when it declares one (M13
    /// Text-Entry, Task 3). `Some(slot)` is the "text entry is open" condition the
    /// App gates hardware-key routing on; `None` (empty stack, or a top tree with
    /// no text entry) means text entry is closed. Only the top tree is consulted —
    /// lower trees are frozen.
    pub fn active_text_entry_target(&self) -> Option<&str> {
        self.stack
            .last()
            .and_then(|t| t.descriptor.text_entry_target.as_deref())
    }

    /// What the TOP tree's commit does, carried from the `PushTree` that opened
    /// it: the App fires the reaction or asks the host on commit (Enter or the
    /// `done` key), then pops the tree. `None` when the stack is empty or the top
    /// tree carries no commit.
    pub fn active_on_commit(&self) -> Option<&PressTarget> {
        self.stack.last().and_then(|t| t.on_commit.as_ref())
    }

    /// Every retained live-stack entry, bottom→top. This is the ownership view:
    /// hidden lower entries remain here so app-side presentation state stays
    /// alive until the entry is actually popped.
    pub fn entries(&self) -> Vec<UiTreeEntry> {
        Self::snapshot_entries(&self.stack)
    }

    /// Borrow every retained pushed descriptor for ownership reconciliation
    /// without cloning snapshot entries on the per-frame path.
    pub fn retained_descriptors(&self) -> impl Iterator<Item = &AnchoredTree> {
        self.stack.iter().map(|tree| &tree.descriptor)
    }

    /// The live-stack entries that should draw, bottom→top. The last
    /// `hideBelow` entry becomes the visible floor while earlier entries remain
    /// retained in [`Self::entries`]. The App prepends always-on layers ahead of
    /// these modal overlays, so `hideBelow` never suppresses a HUD/base layer.
    pub fn visible_entries(&self) -> Vec<UiTreeEntry> {
        let first_visible = self
            .stack
            .iter()
            .rposition(|tree| tree.hide_below)
            .unwrap_or(0);
        Self::snapshot_entries(&self.stack[first_visible..])
    }

    fn snapshot_entries(stack: &[StackedTree]) -> Vec<UiTreeEntry> {
        stack
            .iter()
            .map(|t| UiTreeEntry {
                name: t.name.clone(),
                tier: t.tier,
                descriptor: t.descriptor.clone(),
                capture_mode: t.descriptor.capture_mode,
                on_commit: t.on_commit.clone(),
            })
            .collect()
    }

    /// Build a read snapshot from the live modal stack alone (no HUD layer),
    /// drawn bottom→top. Used by the stack's own tests; the App composes the HUD
    /// layer in front of `entries()` instead.
    #[cfg(test)]
    pub fn build_snapshot(
        &self,
        slot_values: std::collections::HashMap<String, postretro_entities::SlotValue>,
        time_seconds: f64,
    ) -> UiReadSnapshot {
        UiReadSnapshot::with_trees(
            self.entries(),
            slot_values,
            crate::tree::CellValues::new(),
            time_seconds,
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use crate::descriptor::{Align, CaptureMode, ContainerWidget, SpacingValue, Widget};
    use crate::layout::Anchor;

    /// A minimal tree with the given capture mode.
    fn tree(capture_mode: CaptureMode) -> AnchoredTree {
        AnchoredTree {
            anchor: Anchor::Center,
            offset: [0.0, 0.0],
            root: Widget::VStack(ContainerWidget {
                gap: SpacingValue::Literal(0.0),
                padding: SpacingValue::Literal(0.0),
                align: Align::Start,
                width: None,
                scroll: None,
                fill: None,
                border: None,
                id: None,
                focus_neighbors: Default::default(),
                focus: None,
                local_state: None,
                visible_when: None,
                role: None,
                children: vec![],
            }),
            capture_mode,
            initial_focus: None,
            text_entry_target: None,
            accessible_name: None,
            role: None,
            restore_on_return: None,
            background: None,
        }
    }

    /// A capturing tree that declares a text-entry target slot — the "text entry
    /// is open" condition for the top tree.
    fn text_entry_tree(target: &str) -> AnchoredTree {
        let mut t = tree(CaptureMode::Capture);
        t.text_entry_target = Some(target.to_string());
        t
    }

    fn capturing() -> AnchoredTree {
        tree(CaptureMode::Capture)
    }

    fn passthrough() -> AnchoredTree {
        tree(CaptureMode::Passthrough)
    }

    /// Register a pushed-only (non-always-on) engine-tier tree under `name`. The
    /// stack/push tests register through this; tier/always-on don't affect push
    /// behavior, so they use the engine default.
    fn register_pushable(stack: &mut ModalStack, name: &str, tree: AnchoredTree) {
        stack
            .registry_mut()
            .register(name, tree, ScopeTier::Engine, false);
    }

    #[test]
    fn push_named_resolves_through_registry_and_becomes_active() {
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "pauseMenu", capturing());
        assert!(stack.is_empty());

        stack.push_named("pauseMenu", Some("resume".into()));
        assert_eq!(stack.len(), 1);
        assert_eq!(stack.active_name(), Some("pauseMenu"));
    }

    fn names(stack: &ModalStack) -> Vec<String> {
        stack
            .entries()
            .into_iter()
            .map(|entry| entry.name)
            .collect()
    }

    fn with_menus() -> ModalStack {
        let mut stack = ModalStack::new();
        for name in ["pause", "shop", "confirm"] {
            register_pushable(&mut stack, name, capturing());
        }
        stack
    }

    #[test]
    fn an_event_opens_a_tree_once_while_it_is_up_wherever_it_lies() {
        let mut stack = with_menus();
        stack.push_for_event("shop", None);
        stack.push_named("confirm", None);
        stack.push_for_event("shop", None);
        assert_eq!(names(&stack), ["shop", "confirm"]);

        // Committed, it would run something else: another dialog.
        stack.push_for_event("shop", Some("buy".into()));
        assert_eq!(names(&stack), ["shop", "confirm", "shop"]);

        stack.clear_pushed();
        stack.push_for_event("shop", None);
        assert_eq!(names(&stack), ["shop"], "closed, it opens again");
    }

    #[test]
    fn closing_what_events_opened_takes_what_lies_on_it_and_leaves_what_lies_beneath() {
        let mut stack = with_menus();
        stack.push_named("pause", None);
        stack.push_named("confirm", None);
        stack.close_opened_by_events();
        assert_eq!(names(&stack), ["pause", "confirm"], "no event opened one");

        stack.push_for_event("shop", None);
        stack.push_named("confirm", None);
        stack.close_opened_by_events();
        assert_eq!(names(&stack), ["pause", "confirm"]);
    }

    #[test]
    fn push_named_capturing_forces_top_modal_capture_mode() {
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "mainMenu", passthrough());

        stack.push_named_capturing("mainMenu");

        assert_eq!(stack.active_name(), Some("mainMenu"));
        assert_eq!(
            stack.top_capture_mode(),
            CaptureMode::Capture,
            "frontend menus must suppress gameplay even if the registered tree was passthrough",
        );
        assert_eq!(
            stack
                .tree("mainMenu")
                .expect("registered tree remains available")
                .capture_mode,
            CaptureMode::Passthrough,
            "forcing capture mutates only the pushed clone, not the registry tier",
        );
    }

    #[test]
    fn replace_with_frontend_menu_uses_fallback_and_clears_old_stack() {
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "deathScreen", capturing());
        register_pushable(&mut stack, crate::demo::FRONTEND_MENU_NAME, passthrough());
        stack.push_named("deathScreen", None);

        let resolved =
            stack.replace_with_frontend_menu("missingMenu", crate::demo::FRONTEND_MENU_NAME);

        assert_eq!(resolved.as_deref(), Some(crate::demo::FRONTEND_MENU_NAME),);
        assert_eq!(stack.len(), 1, "frontend presentation replaces the stack");
        assert_eq!(stack.active_name(), Some(crate::demo::FRONTEND_MENU_NAME),);
        assert_eq!(stack.top_capture_mode(), CaptureMode::Capture);
    }

    #[test]
    fn replacing_mod_tier_with_omission_reveals_engine_frontend_fallback() {
        let mut stack = ModalStack::new();
        stack.registry_mut().register(
            crate::demo::FRONTEND_MENU_NAME,
            passthrough(),
            ScopeTier::Engine,
            false,
        );
        stack.registry_mut().register(
            crate::demo::FRONTEND_MENU_NAME,
            capturing(),
            ScopeTier::Mod,
            false,
        );
        assert_eq!(
            stack.registry.tier_of(crate::demo::FRONTEND_MENU_NAME),
            Some(ScopeTier::Mod),
            "mod frontend tree shadows the engine fallback while present",
        );

        stack.replace_script_tree_tier(std::iter::empty::<RegisteredUiTree>(), ScopeTier::Mod);

        assert_eq!(
            stack.registry.tier_of(crate::demo::FRONTEND_MENU_NAME),
            Some(ScopeTier::Engine),
            "omitting the mod tree reveals the engine frontend fallback",
        );
        assert!(
            stack.tree(crate::demo::FRONTEND_MENU_NAME).is_some(),
            "the fallback remains resolvable through the UI registry",
        );
    }

    #[test]
    fn push_pop_changes_the_active_top_tree() {
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "hud", passthrough());
        register_pushable(&mut stack, "pause", capturing());

        stack.push_named("hud", None);
        stack.push_named("pause", None);
        // Two trees on the stack; the LAST pushed is active (top).
        assert_eq!(stack.len(), 2);
        assert_eq!(stack.active_name(), Some("pause"));

        // Popping restores the lower tree as active.
        stack.pop();
        assert_eq!(stack.len(), 1);
        assert_eq!(stack.active_name(), Some("hud"));
    }

    #[test]
    fn contains_pushed_keeps_frontend_root_visible_under_a_submenu() {
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "frontend.menuTree", capturing());
        register_pushable(&mut stack, "frontend.options", capturing());

        stack.push_named("frontend.menuTree", None);
        stack.push_named("frontend.options", None);

        assert_eq!(stack.active_name(), Some("frontend.options"));
        assert!(stack.contains_pushed("frontend.menuTree"));
        assert!(stack.contains_pushed("frontend.options"));

        stack.pop();
        assert_eq!(stack.active_name(), Some("frontend.menuTree"));
        assert!(stack.contains_pushed("frontend.menuTree"));
        assert!(!stack.contains_pushed("frontend.options"));
    }

    #[test]
    fn push_unknown_name_warns_and_is_a_noop_no_panic() {
        let mut stack = ModalStack::new();
        // No registration for "ghost"; the push must not panic and must not grow
        // the stack.
        stack.push_named("ghost", None);
        assert!(stack.is_empty(), "unknown tree name must not push anything");
    }

    #[test]
    fn pop_on_empty_stack_is_a_noop_no_panic() {
        let mut stack = ModalStack::new();
        stack.pop();
        assert!(stack.is_empty());
    }

    #[test]
    fn top_capturing_tree_drives_capture_mode() {
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "hud", passthrough());
        register_pushable(&mut stack, "pause", capturing());

        // Empty stack => passthrough (gameplay keeps input).
        assert_eq!(stack.top_capture_mode(), CaptureMode::Passthrough);

        // HUD (passthrough) on the stack => still passthrough; a HUD never
        // captures.
        stack.push_named("hud", None);
        assert_eq!(
            stack.top_capture_mode(),
            CaptureMode::Passthrough,
            "a passthrough HUD never captures",
        );

        // A capturing modal on top => capture (cursor releases, player input is gated).
        stack.push_named("pause", None);
        assert_eq!(stack.top_capture_mode(), CaptureMode::Capture);

        // Popping the modal restores the HUD's passthrough.
        stack.pop();
        assert_eq!(stack.top_capture_mode(), CaptureMode::Passthrough);
    }

    #[test]
    fn snapshot_preserves_bottom_to_top_painter_order() {
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "hud", passthrough());
        register_pushable(&mut stack, "pause", capturing());
        stack.push_named("hud", None);
        stack.push_named("pause", None);

        let snapshot = stack.build_snapshot(HashMap::new(), 0.0);
        // trees[0] is the bottom (HUD), the last entry is the top (pause).
        assert_eq!(snapshot.trees.len(), 2);
        assert_eq!(snapshot.trees[0].name, "hud");
        assert_eq!(snapshot.trees[1].name, "pause");
        // The top entry carries the capturing mode; the bottom passes through.
        assert_eq!(snapshot.trees[0].capture_mode, CaptureMode::Passthrough);
        assert_eq!(snapshot.trees[1].capture_mode, CaptureMode::Capture);
    }

    #[test]
    fn hide_below_omits_lower_pushed_trees_until_pop() {
        let mut stack = ModalStack::new();
        stack
            .registry_mut()
            .register("hud", passthrough(), ScopeTier::Engine, true);
        register_pushable(&mut stack, "title", capturing());
        stack.register_script_trees(
            [RegisteredUiTree {
                name: "options".to_string(),
                tree: capturing(),
                always_on: false,
                hide_below: true,
            }],
            ScopeTier::Mod,
        );

        stack.push_named("title", None);
        stack.push_named("options", None);

        assert!(stack.contains_pushed("title"));
        assert_eq!(stack.entries().len(), 2, "both entries stay retained");
        assert_eq!(stack.visible_entries().len(), 1);
        assert_eq!(stack.visible_entries()[0].name, "options");
        let mut composed = stack.always_on_layers();
        composed.extend(stack.visible_entries());
        assert_eq!(
            composed
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["hud", "options"],
            "hideBelow affects pushed entries without suppressing base layers"
        );

        stack.pop();
        assert_eq!(stack.entries().len(), 1);
        assert_eq!(stack.entries()[0].name, "title");
    }

    /// An engine panel or dialog owns the screen however it is pushed: by
    /// name, as the accessibility panel and display-mode confirm are, or as a
    /// built descriptor, as the controls panel and its prompt and dialog are.
    /// Under it, a menu that never asked for `hideBelow` stops drawing.
    #[test]
    fn engine_panels_hide_the_menu_beneath_on_every_push_path() {
        for name in crate::demo::ENGINE_PANEL_NAMES {
            for by_name in [true, false] {
                let mut stack = ModalStack::new();
                stack
                    .registry_mut()
                    .register("hud", passthrough(), ScopeTier::Engine, true);
                register_pushable(&mut stack, "options", capturing());
                stack.push_named("options", None);
                if by_name {
                    register_pushable(&mut stack, name, capturing());
                    stack.push_named(name, None);
                } else {
                    stack.push(name, capturing());
                }
                let visible: Vec<_> = stack
                    .visible_entries()
                    .into_iter()
                    .map(|entry| entry.name)
                    .collect();
                assert_eq!(
                    visible,
                    vec![name.to_string()],
                    "{name}, by name: {by_name}"
                );
                assert_eq!(stack.entries().len(), 2, "{name}: the menu stays retained");
                stack.pop();
                assert_eq!(
                    stack.visible_entries()[0].name,
                    "options",
                    "{name}: closing the panel shows the menu again"
                );
            }
        }

        // An ordinary engine push keeps drawing over what is beneath.
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "options", capturing());
        stack.push_named("options", None);
        stack.push("someDialog", capturing());
        assert_eq!(stack.visible_entries().len(), 2);
    }

    #[test]
    fn empty_stack_builds_an_empty_snapshot() {
        let stack = ModalStack::new();
        let snapshot = stack.build_snapshot(HashMap::new(), 0.0);
        assert!(
            snapshot.trees.is_empty(),
            "an empty stack publishes no trees (UI pass early-outs)",
        );
    }

    #[test]
    fn on_commit_is_carried_through_the_snapshot_entry() {
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "dialog", capturing());
        stack.push_named("dialog", Some("onYes".into()));

        let snapshot = stack.build_snapshot(HashMap::new(), 0.0);
        assert_eq!(
            snapshot.trees[0].on_commit,
            Some("onYes".into()),
            "the onCommit reaction rides the entry (carried, not fired)",
        );
    }

    #[test]
    fn active_text_entry_target_reads_only_the_top_tree() {
        // Only the TOP tree's text-entry target is consulted; a lower text-entry
        // tree under a plain capturing tree reads as closed.
        let mut stack = ModalStack::new();
        stack.push("editor", text_entry_tree("ui.textEntry"));
        assert_eq!(stack.active_text_entry_target(), Some("ui.textEntry"));

        // A non-text-entry tree on top closes text entry (the lower one is frozen).
        stack.push("confirm", capturing());
        assert_eq!(
            stack.active_text_entry_target(),
            None,
            "a top tree without a text-entry target reads as closed",
        );

        // Popping it restores the editor's target.
        stack.pop();
        assert_eq!(stack.active_text_entry_target(), Some("ui.textEntry"));
    }

    #[test]
    fn active_text_entry_target_is_none_on_empty_stack() {
        let stack = ModalStack::new();
        assert_eq!(stack.active_text_entry_target(), None);
    }

    #[test]
    fn active_on_commit_reads_the_top_trees_carried_reaction() {
        // The top tree's carried `on_commit` (from `PushTree { on_commit }`) is
        // exposed for the App to fire on commit; a tree pushed without one reads None.
        let mut stack = ModalStack::new();
        register_pushable(&mut stack, "dialog", capturing());
        stack.push_named("dialog", Some("onNameEntered".into()));
        assert_eq!(stack.active_on_commit(), Some(&"onNameEntered".into()));

        stack.push_named("dialog", None);
        assert_eq!(stack.active_on_commit(), None);
    }

    #[test]
    fn engine_push_api_pushes_a_descriptor_directly() {
        // The engine push/pop API takes a descriptor, not a registered name — the
        // pause/dialog path opened from Rust.
        let mut stack = ModalStack::new();
        stack.push("engineDialog", capturing());
        assert_eq!(stack.active_name(), Some("engineDialog"));
        assert_eq!(stack.top_capture_mode(), CaptureMode::Capture);
    }

    // ----- Tiered registry (engine < mod < level) + always-on compose -----

    /// A tree carrying an `id` on its root so descriptor identity is observable
    /// across tier replacements (the bare helper trees are structurally equal).
    fn identified(capture_mode: CaptureMode, root_id: &str) -> AnchoredTree {
        let mut t = tree(capture_mode);
        if let Widget::VStack(c) = &mut t.root {
            c.id = Some(root_id.to_string());
        }
        t
    }

    /// The `id` on a tree's root (set by `identified`), for asserting which
    /// descriptor won a tiered resolution.
    fn root_id(tree: &AnchoredTree) -> Option<&str> {
        match &tree.root {
            Widget::VStack(c) => c.id.as_deref(),
            _ => None,
        }
    }

    #[test]
    fn mod_tier_shadows_engine_entry_of_the_same_name() {
        // engine < mod: a mod registration under an existing engine name replaces
        // it in the single map slot (last-wins). Resolution stays the &self
        // `ModalStack::tree` seam and returns the mod descriptor.
        let mut stack = ModalStack::new();
        let reg = stack.registry_mut();
        reg.register(
            "hud",
            identified(CaptureMode::Passthrough, "engineHud"),
            ScopeTier::Engine,
            true,
        );
        // The shadow warning fires here (engine entry under "hud" already exists).
        reg.register(
            "hud",
            identified(CaptureMode::Passthrough, "modHud"),
            ScopeTier::Mod,
            true,
        );

        // The resolved entry is mod tier, but the engine fallback remains stored.
        assert!(stack.registry.has_tier("hud", ScopeTier::Engine));
        assert!(stack.registry.has_tier("hud", ScopeTier::Mod));
        assert_eq!(stack.registry.tier_of("hud"), Some(ScopeTier::Mod));
        assert_eq!(
            stack.tree("hud").and_then(root_id),
            Some("modHud"),
            "the mod tree shadows the engine built-in under the same name",
        );
    }

    #[test]
    fn engine_registration_does_not_shadow_a_later_mod_under_a_new_name() {
        // A mod tree under a NEW name does not replace any engine entry — both
        // coexist; tiered resolution returns each by its own name.
        let mut stack = ModalStack::new();
        let reg = stack.registry_mut();
        reg.register(
            "hud",
            identified(CaptureMode::Passthrough, "engineHud"),
            ScopeTier::Engine,
            true,
        );
        reg.register(
            "modOverlay",
            identified(CaptureMode::Passthrough, "overlay"),
            ScopeTier::Mod,
            true,
        );

        assert_eq!(stack.registry.tier_of("hud"), Some(ScopeTier::Engine));
        assert_eq!(stack.registry.tier_of("modOverlay"), Some(ScopeTier::Mod));
        assert_eq!(stack.tree("hud").and_then(root_id), Some("engineHud"));
        assert_eq!(stack.tree("modOverlay").and_then(root_id), Some("overlay"));
    }

    #[test]
    fn always_on_layers_compose_engine_first_then_mod_each_sorted_by_name() {
        // Always-on trees compose as base layers in a deterministic painter order:
        // engine tier (base) first, then mod tier (overlay), each group sorted by
        // name — independent of HashMap iteration order. Pushed-only modals
        // (always_on = false) never appear among the base layers.
        let mut stack = ModalStack::new();
        let reg = stack.registry_mut();
        reg.register("hud", passthrough(), ScopeTier::Engine, true);
        reg.register("engineBg", passthrough(), ScopeTier::Engine, true);
        reg.register("zModOverlay", passthrough(), ScopeTier::Mod, true);
        reg.register("aModOverlay", passthrough(), ScopeTier::Mod, true);
        // A pushed-only modal must NOT compose as a base layer.
        reg.register("pause", capturing(), ScopeTier::Engine, false);

        let names: Vec<String> = stack
            .always_on_layers()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            names,
            vec![
                "engineBg".to_string(), // engine tier, sorted by name
                "hud".to_string(),
                "aModOverlay".to_string(), // mod tier, sorted by name, above engine
                "zModOverlay".to_string(),
            ],
            "engine tier composes below mod tier; each group is sorted by name",
        );
    }

    #[test]
    fn compose_assembles_base_layers_below_pushed_modals() {
        // The compose order the App publishes: always-on base layers (bottom),
        // then pushed modal entries (top), in one snapshot `trees` vec.
        let mut stack = ModalStack::new();
        stack
            .registry_mut()
            .register("hud", passthrough(), ScopeTier::Engine, true);
        register_pushable(&mut stack, "pause", capturing());
        stack.push_named("pause", None);

        // Mirror the App's compose step (main.rs): always_on_layers ++ entries.
        let mut trees = stack.always_on_layers();
        trees.extend(stack.entries());

        let names: Vec<&str> = trees.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["hud", "pause"],
            "base/always-on layers compose below pushed modal entries",
        );
    }

    #[test]
    fn always_on_layer_never_captures_or_takes_focus_even_if_it_declares_capture() {
        // CAPTURE/FOCUS INVARIANT: an always-on tree declaring captureMode: Capture
        // composes as a base layer but is NOT on the pushed modal stack, which is
        // the SOLE source of top_capture_mode / active_name / active_text_entry.
        // So it must never capture input or take focus.
        let mut stack = ModalStack::new();
        stack.registry_mut().register(
            "greedyHud",
            text_entry_tree("ui.textEntry"), // capturing + declares text entry
            ScopeTier::Engine,
            true,
        );

        // It DOES compose as a base layer (it renders)...
        let layers = stack.always_on_layers();
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].name, "greedyHud");
        // ...but the pushed stack is empty, so it captures/focuses nothing.
        assert!(stack.is_empty());
        assert_eq!(
            stack.top_capture_mode(),
            CaptureMode::Passthrough,
            "an always-on layer declaring Capture must not capture — the pushed \
             stack is empty",
        );
        assert_eq!(
            stack.active_name(),
            None,
            "an always-on layer never becomes the active (focused) tree",
        );
        assert_eq!(
            stack.active_text_entry_target(),
            None,
            "an always-on layer never opens text entry, even if it declares a target",
        );
    }

    // ----- Script-tree drain into the tiered registry (Task 3) -----

    /// A `RegisteredUiTree` envelope as the manifest parsers produce it: a named,
    /// identified tree plus its `always_on` registration attribute. Mirrors what
    /// `ModManifest` / `setupLevel` return through `RegisteredUiTree` (Task 1).
    fn registered(name: &str, root_id: &str, always_on: bool) -> RegisteredUiTree {
        RegisteredUiTree {
            name: name.to_string(),
            tree: identified(CaptureMode::Passthrough, root_id),
            always_on,
            hide_below: false,
        }
    }

    #[test]
    fn mod_manifest_tree_is_resolvable_at_mod_tier_after_registration() {
        // A `ModManifest.uiTrees` tree resolves by name through the tiered
        // registry after mod-init, at the mod tier — the cold-boot drain point
        // feeding the by-name render resolution seam.
        let mut stack = ModalStack::new();
        stack.register_script_trees(
            vec![registered("objectiveBoard", "modBoard", false)],
            ScopeTier::Mod,
        );

        assert_eq!(
            stack.registry.tier_of("objectiveBoard"),
            Some(ScopeTier::Mod)
        );
        assert_eq!(
            stack.tree("objectiveBoard").and_then(root_id),
            Some("modBoard"),
            "a ModManifest tree resolves by name through the registry after the drain",
        );
    }

    #[test]
    fn mod_tree_under_engine_hud_name_shadows_the_engine_hud() {
        // The reskin path: an engine HUD registered at boot, then a mod tree
        // drained under the SAME name from `ModManifest.uiTrees`, shadows it
        // (last-wins).
        // The shadow warning is emitted by `UiTreeRegistry::register` (Task 2);
        // here we prove the drain actually registers the mod tree at `Mod` tier
        // under that name so the shadow takes effect.
        let mut stack = ModalStack::new();
        stack.registry_mut().register(
            "hud",
            identified(CaptureMode::Passthrough, "engineHud"),
            ScopeTier::Engine,
            true,
        );

        stack.register_script_trees(vec![registered("hud", "modHud", true)], ScopeTier::Mod);

        assert_eq!(stack.registry.tier_of("hud"), Some(ScopeTier::Mod));
        assert_eq!(
            stack.tree("hud").and_then(root_id),
            Some("modHud"),
            "the drained mod tree shadows the engine HUD under the same name",
        );
    }

    #[test]
    fn setup_level_trees_register_into_the_level_tier() {
        // Level-scope trees live in the level tier so unload can clear them
        // without disturbing mod-scope trees.
        let mut stack = ModalStack::new();
        stack.register_script_trees(
            vec![registered("levelBanner", "banner", true)],
            ScopeTier::Level,
        );

        assert_eq!(
            stack.registry.tier_of("levelBanner"),
            Some(ScopeTier::Level)
        );
        assert_eq!(
            stack.tree("levelBanner").and_then(root_id),
            Some("banner"),
            "a setupLevel tree is resolvable in the level tier after level load",
        );
    }

    #[test]
    fn clearing_level_tier_removes_level_trees_and_reveals_mod_fallback() {
        let mut stack = ModalStack::new();
        stack.register_script_trees(
            vec![
                registered("hud", "modHud", true),
                registered("modDialog", "modDialog", false),
            ],
            ScopeTier::Mod,
        );
        stack.register_script_trees(
            vec![
                registered("hud", "levelHud", true),
                registered("levelDialog", "levelDialog", false),
            ],
            ScopeTier::Level,
        );
        stack.push_named("levelDialog", None);
        stack.push_named("modDialog", None);

        stack.clear_script_tree_tier(ScopeTier::Level);

        assert!(!stack.registry.has_tier("hud", ScopeTier::Level));
        assert_eq!(
            stack.tree("hud").and_then(root_id),
            Some("modHud"),
            "clearing the level tier reveals the mod HUD fallback",
        );
        assert!(
            stack.tree("levelDialog").is_none(),
            "level-only tree registration is removed",
        );
        let stack_names: Vec<String> = stack
            .entries()
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(
            stack_names,
            vec!["modDialog".to_string()],
            "live stack entries opened from level trees are removed, mod entries survive",
        );
    }

    #[test]
    fn duplicate_drained_name_is_last_wins_and_never_aborts() {
        // A malformed/duplicate registration must not abort the drain: a second
        // entry under the same name wins (last-wins), the first is replaced, and
        // the whole drain completes for the remaining entries.
        let mut stack = ModalStack::new();
        stack.register_script_trees(
            vec![
                registered("dup", "first", false),
                registered("dup", "second", false),
                registered("other", "kept", false),
            ],
            ScopeTier::Mod,
        );

        assert_eq!(
            stack.tree("dup").and_then(root_id),
            Some("second"),
            "a duplicate name within one drain is last-wins, not an abort",
        );
        assert_eq!(
            stack.tree("other").and_then(root_id),
            Some("kept"),
            "entries after a duplicate still register — the drain never aborts",
        );
    }

    #[test]
    fn replacing_mod_tier_omits_hud_and_reveals_engine_fallback() {
        let mut stack = ModalStack::new();
        stack.registry_mut().register(
            "hud",
            identified(CaptureMode::Passthrough, "engineHud"),
            ScopeTier::Engine,
            true,
        );
        stack.register_script_trees(
            vec![
                registered("hud", "modHud", true),
                registered("hud.reticle", "reticle", true),
            ],
            ScopeTier::Mod,
        );

        stack.replace_script_tree_tier(
            vec![registered("hud.reticle", "reticleV2", true)],
            ScopeTier::Mod,
        );

        assert!(stack.registry.has_tier("hud", ScopeTier::Engine));
        assert!(!stack.registry.has_tier("hud", ScopeTier::Mod));
        assert_eq!(
            stack.tree("hud").and_then(root_id),
            Some("engineHud"),
            "omitting hud from the staged mod snapshot reveals the engine fallback",
        );
        assert_eq!(
            stack.tree("hud.reticle").and_then(root_id),
            Some("reticleV2"),
            "the new mod tier snapshot replaces previous mod entries",
        );
    }

    #[test]
    fn replacing_mod_tier_updates_always_on_next_read_but_keeps_pushed_modal_stable() {
        let mut stack = ModalStack::new();
        stack.register_script_trees(
            vec![
                registered("hud", "modHudV1", true),
                registered("dialog", "dialogV1", false),
            ],
            ScopeTier::Mod,
        );
        stack.push_named("dialog", None);

        stack.replace_script_tree_tier(
            vec![
                registered("hud", "modHudV2", true),
                registered("dialog", "dialogV2", false),
            ],
            ScopeTier::Mod,
        );

        let always_on = stack.always_on_layers();
        assert_eq!(always_on.len(), 1);
        assert_eq!(root_id(&always_on[0].descriptor), Some("modHudV2"));
        assert_eq!(
            stack.entries()[0].descriptor.root,
            identified(CaptureMode::Passthrough, "dialogV1").root,
            "already-pushed modal instances keep their cloned descriptor",
        );

        stack.pop();
        stack.push_named("dialog", None);
        assert_eq!(
            stack.entries()[0].descriptor.root,
            identified(CaptureMode::Passthrough, "dialogV2").root,
            "reopening resolves the updated registry entry",
        );
    }

    /// Hub AC 11: a mod- or level-scope tree under the panel's reserved name is
    /// rejected on every registration path, and the engine panel remains. Other
    /// built-in names keep their shadowing.
    #[test]
    fn engine_panel_and_confirm_names_are_reserved_on_every_registration_path() {
        use crate::demo::{ACCESSIBILITY_PANEL_NAME, DISPLAY_MODE_CONFIRM_NAME, PAUSE_MENU_NAME};
        use log::Level;
        use postretro_test_log_capture::LogCapture;

        let engine = tree(CaptureMode::Capture);
        let impostor = AnchoredTree {
            capture_mode: CaptureMode::Passthrough,
            ..tree(CaptureMode::Capture)
        };
        let script = |name: &str| RegisteredUiTree {
            name: name.to_string(),
            tree: impostor.clone(),
            always_on: false,
            hide_below: false,
        };

        let capture = LogCapture::start();
        let mut stack = ModalStack::new();
        stack
            .registry_mut()
            .register(PAUSE_MENU_NAME, engine.clone(), ScopeTier::Engine, false);
        for name in [
            ACCESSIBILITY_PANEL_NAME,
            DISPLAY_MODE_CONFIRM_NAME,
            crate::demo::CONTROLS_PANEL_NAME,
            crate::demo::CONTROLS_CAPTURE_NAME,
            crate::demo::CONTROLS_DIALOG_NAME,
        ] {
            stack
                .registry_mut()
                .register(name, engine.clone(), ScopeTier::Engine, false);
            stack.register_script_trees([script(name)], ScopeTier::Mod);
            stack.register_script_trees([script(name)], ScopeTier::Level);
            stack.replace_script_tree_tier([script(name), script(PAUSE_MENU_NAME)], ScopeTier::Mod);
            let (tier, panel) = stack.resolve_with_tier(name).unwrap();
            assert_eq!(tier, ScopeTier::Engine);
            assert_eq!(panel.capture_mode, CaptureMode::Capture);
            stack.push_named(name, None);
            assert_eq!(stack.active_name(), Some(name));
            stack.pop();
        }
        let (pause_tier, _) = stack.resolve_with_tier(PAUSE_MENU_NAME).unwrap();
        assert_eq!(pause_tier, ScopeTier::Mod, "pauseMenu still shadows");

        let rejections = capture
            .records()
            .iter()
            .filter(|r| {
                r.level == Level::Warn
                    && r.message.contains("reserved for an engine panel or dialog")
            })
            .count();
        assert_eq!(
            rejections, 15,
            "mod init, level load and staged reload each warn"
        );
    }
}
