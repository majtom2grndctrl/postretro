// App-side UI focus engine: consumes queued nav intents + tracked cursor, moves
// focus through containers by policy, resolves pointer hits, runs the dt-clocked
// hold-to-repeat timer, and reports the focused node id back for the focus ring.
// Pure CPU, no GPU, no taffy — it operates on the renderer's exported focus rect
// list (the reverse twin of the app→renderer snapshot).
// See: context/lib/ui.md §4 · context/lib/input.md §7

//! The focus engine runs in the input/game-logic stage (frame-order rule: it
//! consumes intents, moves focus, and the focused id rides the next snapshot — the
//! renderer only displays). State is keyed per stack tree, so a frozen lower tree
//! keeps its focus while the top tree navigates; only the TOP tree takes focus and
//! activation.
//!
//! It consumes the [`FocusRectList`](postretro_ui::tree::FocusRectList) the
//! renderer published the PREVIOUS frame (the N→N+1 contract applied in reverse),
//! so the focus ring may trail a focus change by one frame — the same latency every
//! UI event carries.

use crate::input::ui_dispatch::PointerPos;
use crate::input::ui_nav::NavIntent;
use crate::input::ui_pointer::PointerIntent;
use postretro_ui::tree::{FocusRectList, NodeInteraction, RepeatPolicy};

mod nesting;
mod repeat;
mod slider;
mod slider_drag;
#[cfg(test)]
mod slider_drag_tests;
#[cfg(test)]
mod tests;
mod traversal;

use nesting::{Candidate, first_enabled_stop, group_contains, step_from};
use repeat::{ConfirmRepeatClock, ENGINE_DEFAULT_REPEAT, RepeatClock, RepeatTimer};
pub use slider::{SliderStep, SliderWrite, slider_value, snap_to_step};
use slider_drag::SliderDragState;
pub use slider_drag::SliderSet;
use traversal::{Dir, hit_test_topmost, initial_focus_id, linear_index_step, neighbor_override};

/// Pointer-vs-focus interaction mode, taken as an input (the app writes the
/// `input.mode` slot). In `Pointer` mode, cursor motion moves focus
/// (hover-focus); in `Focus` mode, the cursor never moves focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputMode {
    /// Pointer drives focus: hover moves focus, clicks hit-test by topmost z.
    Pointer,
    /// Directional nav drives focus: hover is ignored.
    #[default]
    Focus,
}

impl InputMode {
    /// The stable wire name for the engine-owned `input.mode` enum slot
    /// (`"pointer"` / `"focus"`). The App-side input-mode writer maps a mode
    /// transition to this string; a `text` widget bound to `input.mode` displays
    /// it. Matches the enum values declared on the slot in `slot_table.rs`.
    pub fn wire_name(self) -> &'static str {
        match self {
            InputMode::Pointer => "pointer",
            InputMode::Focus => "focus",
        }
    }

    /// Whether the OS cursor should be VISIBLE for this mode while a capturing UI
    /// tree is on the stack. `Pointer` shows the cursor (the
    /// user is pointing); `Focus` hides it (the user is navigating with stick /
    /// D-pad / keys, so the cursor would be a distraction). Inert when no
    /// capturing tree is up — the caller gates on that. See: context/lib/input.md §5.
    pub fn cursor_visible(self) -> bool {
        matches!(self, InputMode::Pointer)
    }

    /// Whether the focus RING should be shown for this mode while a capturing UI
    /// tree is on the stack. The complement of [`cursor_visible`]: `Focus` shows
    /// the ring (directional nav needs it), `Pointer` hides it (the cursor is the
    /// indicator). Inert when no capturing tree is up — the caller gates on that.
    pub fn ring_visible(self) -> bool {
        matches!(self, InputMode::Focus)
    }
}

/// One stack tree's focus state, keyed by tree identity (the stack-position key
/// the engine is driven with). Holds the focused node id and whether this tree has
/// been initialized (so re-activation can choose restore-vs-initial).
#[derive(Debug, Clone, Default)]
struct TreeFocus {
    /// The focused node id, or `None` before initialization / when the tree has no
    /// focusable nodes.
    focused: Option<String>,
    /// True once this tree has selected an initial focus at least once.
    initialized: bool,
}

/// The app-side focus engine. One per app; tracks per-tree focus state and the
/// active (top) tree's repeat clock. Driven each game-logic phase with the top
/// tree's key + the focus rect list the renderer published last frame.
#[derive(Debug, Default)]
pub struct UiFocusEngine {
    /// Per-tree focus state keyed by the stable per-tree key (the modal stack uses
    /// the registry name; the HUD uses `"hud"`). A frozen lower tree keeps its
    /// entry so a returning pop can restore it.
    trees: std::collections::HashMap<String, TreeFocus>,
    /// The key of the tree that was active (top) last engine tick, to detect a
    /// stack change (push/pop) and run restore/initial selection.
    active_key: Option<String>,
    /// Hold-to-repeat clock for the active tree's currently held direction.
    repeat: Option<RepeatClock>,
    /// Activation-repeat clock for a held confirm: the `repeatOnHold` button it
    /// landed on (the on-screen keyboard's backspace) and that button's timing.
    /// `Some` only while the confirm is held and focus stays on the button.
    confirm_repeat: Option<(String, ConfirmRepeatClock)>,
    /// Activation-repeat clock for a held text shortcut: the key it activates
    /// and that key's `repeatOnHold` timing.
    shortcut_repeat: Option<(String, ConfirmRepeatClock)>,
    /// The member last focused in each nested group, keyed by tree and group
    /// index; entering the group lands there. Validated on use, since a
    /// rebuild may renumber groups or remove the member. Nested by tree so a
    /// lookup by `&str` key allocates nothing.
    group_memory: std::collections::HashMap<String, std::collections::HashMap<usize, String>>,
    /// The pointer drag on a slider's track.
    drag: SliderDragState,
}

/// One input event of a tick. Nav and pointer events share one list, in the order
/// they arrived, so each acts on the focus the one before it left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FocusEvent {
    Nav(NavIntent),
    Pointer(PointerIntent),
}

/// Result of one focus-engine tick: the focused node id to send back on the next
/// snapshot (drives the focus ring), and what the app carries out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FocusTickResult {
    /// The id of the focused node in the active tree, or `None` when nothing is
    /// focusable. Rides the next `UiReadSnapshot` so the UI pass draws the ring.
    pub focused: Option<String>,
    /// True when a `cancel` intent fired this tick. Wired to back-out by the app.
    pub cancelled: bool,
    /// The nodes activated this tick, in order: each is the one a confirm, click
    /// or tab intent landed on, wherever later events moved focus. The app fires
    /// each one's `onPress`.
    pub activations: Vec<String>,
    /// Slider steps and drag values this tick produced, in order.
    pub slider_writes: Vec<SliderWrite>,
}

impl FocusTickResult {
    /// A confirm or click landed on `id`. Two on one node in a tick activate it
    /// once.
    fn activate(&mut self, id: &str) {
        if self.activations.last().is_none_or(|last| last != id) {
            self.activations.push(id.to_string());
        }
    }
}

impl UiFocusEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Run one focus-engine tick for the active (top) tree.
    ///
    /// - `active_key`: the stable per-tree key of the top stack tree, or `None`
    ///   when no gameplay UI tree is active (the engine then focuses nothing).
    /// - `rects`: the focus rect list the renderer exported for the active tree
    ///   LAST frame (reverse N→N+1). `None` when none was published.
    /// - `events`: the nav and pointer events delivered this frame, in arrival
    ///   order (already filtered to the active tree by the capture seam).
    /// - `cursor`: the tracked cursor position (device px), or `None`.
    /// - `mode`: pointer-vs-focus interaction mode (the app writes it).
    /// - `dt`: seconds since the last tick, for the hold-to-repeat clock.
    pub fn advance(
        &mut self,
        active_key: Option<&str>,
        rects: Option<&FocusRectList>,
        events: &[FocusEvent],
        cursor: Option<PointerPos>,
        mode: InputMode,
        dt: f32,
    ) -> FocusTickResult {
        // Whatever path the tick takes, a drag whose slider is gone ends.
        self.drag.begin_frame(active_key, rects);
        let Some(active_key) = active_key else {
            // No active tree: clear the active marker and the repeat clock, focus
            // nothing. Lower trees' saved focus is retained for a future return.
            self.active_key = None;
            self.repeat = None;
            return FocusTickResult::default();
        };
        let Some(rects) = rects else {
            // The active tree published no rect list yet (first frame after a
            // push, or the export still describes the tree a pop removed this
            // frame). Focus nothing, and leave the active key unchanged so the
            // next tick with this tree's own export still sees the change. A tree
            // popped earlier this frame must not reset the revealed tree's focus.
            return FocusTickResult::default();
        };

        // Stack change detection: the active tree differs from last tick (a push or
        // a returning pop). Drop the repeat clock (a new tree must re-arm) and
        // ensure the now-active tree's focus is selected: restore its saved focus
        // unless the tree sets `restoreOnReturn: false`, else (re)select its initial
        // focus.
        let stack_changed = self.active_key.as_deref() != Some(active_key);
        if stack_changed {
            self.repeat = None;
            self.confirm_repeat = None;
            self.shortcut_repeat = None;
        }
        self.ensure_initialized(active_key, rects, stack_changed);
        self.active_key = Some(active_key.to_string());

        // Drop a focused id that no longer exists in the current rect list (a
        // structural rebuild removed the node); fall back to the initial focus.
        if let Some(focused) = self.focused_id(active_key)
            && !rects.rects.iter().any(|r| r.id == focused)
        {
            let initial = initial_focus_id(rects);
            self.set_focused(active_key, initial);
        }

        let mut result = FocusTickResult::default();

        // In Pointer mode cursor motion moves focus (hover). Hover is tracked cursor
        // state, never a queued event, so it applies here, ahead of the events.
        // A slider drag keeps focus while the cursor crosses other controls.
        if mode == InputMode::Pointer
            && !self.drag.is_live()
            && let Some(cursor) = cursor
            && let Some(hit) = hit_test_topmost(rects, cursor)
        {
            self.set_focused(active_key, Some(hit.to_string()));
        }

        // Each event acts on the focus the one before it left. A directional press
        // moves focus and arms the hold-to-repeat clock; cancel fires once and never
        // repeats. Confirm fires once AND, on a `repeatOnHold` button, arms the
        // activation-repeat clock (the one activation-repeat exception).
        let mut direction_pressed = false;
        let mut confirm_pressed = false;
        // The tab a tab intent selected earlier this tick: two intents on one
        // frame advance two tabs, though the export still shows the old one.
        let mut pending_tab: Option<usize> = None;
        for &event in events {
            let nav = match event {
                FocusEvent::Nav(nav) => nav,
                FocusEvent::Pointer(pointer) => {
                    self.drive_slider_drag(active_key, rects, pointer, &mut result.slider_writes);
                    // A click hit-tests by topmost z in either mode, and activates
                    // the node it focuses.
                    if let PointerIntent::Press { pos, .. } = pointer
                        && let Some(hit) = hit_test_topmost(rects, pos)
                    {
                        self.set_focused(active_key, Some(hit.to_string()));
                        result.activate(hit);
                    }
                    continue;
                }
            };
            // Any nav press ends a drag, then does its own job.
            self.drag.end();
            // The focused slider gets first refusal on its `capturesNav` names; a
            // captured press never moves focus.
            if let Some(capture) =
                self.capture_slider_nav(active_key, rects, nav, &mut result.slider_writes)
            {
                if let Some(dir) = capture.held {
                    self.arm_repeat(active_key, rects, dir);
                    direction_pressed = true;
                }
                continue;
            }
            match nav {
                NavIntent::Confirm => {
                    if let Some(focused) = self.focused_id(active_key) {
                        result.activate(focused);
                    }
                    self.arm_confirm_repeat(active_key, rects);
                    confirm_pressed = true;
                }
                NavIntent::Cancel => result.cancelled = true,
                NavIntent::Next => self.step_linear(active_key, rects, 1),
                NavIntent::Prev => self.step_linear(active_key, rects, -1),
                NavIntent::TabNext => {
                    self.step_tab(active_key, rects, 1, &mut pending_tab, &mut result);
                }
                NavIntent::TabPrev => {
                    self.step_tab(active_key, rects, -1, &mut pending_tab, &mut result);
                }
                other => {
                    if let Some(dir) = Dir::from_nav(other) {
                        self.move_focus(active_key, rects, dir);
                        self.arm_repeat(active_key, rects, dir);
                        direction_pressed = true;
                    }
                }
            }
        }

        // Hold-to-repeat: the intent stream carries one edge per physical press
        // (held repeats are suppressed at the input edge), so a held direction shows
        // up as one intent, then none. The clock turns that silence into repeats,
        // from the tick after the press.
        if !direction_pressed {
            self.advance_repeat(active_key, rects, dt, &mut result.slider_writes);
        }

        // A held confirm repeats its button's activation the same way. Released
        // externally (the app drives `release_confirm_repeat`).
        if !confirm_pressed && let Some(button) = self.advance_confirm_repeat(active_key, dt) {
            result.activate(&button);
        }

        self.remember_group_focus(active_key, rects);
        result.focused = self.focused_id(active_key).map(str::to_string);
        result
    }

    /// Record the focused node as the last-focused member of every group that
    /// holds it, so re-entering any of them lands back on it. Runs every tick, so
    /// it allocates only when a group's remembered member actually changes.
    fn remember_group_focus(&mut self, key: &str, rects: &FocusRectList) {
        // Field access (not `focused_id`) keeps `focused` borrowing only `trees`,
        // leaving `group_memory` free to mutate below.
        let Some(focused) = self.trees.get(key).and_then(|t| t.focused.as_deref()) else {
            return;
        };
        let Some(rect) = rects.rects.iter().position(|r| r.id == focused) else {
            return;
        };
        let mut group = rects.rects[rect].group;
        while let Some(g) = group {
            let unchanged = self
                .group_memory
                .get(key)
                .and_then(|m| m.get(&g))
                .is_some_and(|id| id.as_str() == focused);
            if !unchanged {
                self.group_memory
                    .entry(key.to_string())
                    .or_default()
                    .insert(g, focused.to_string());
            }
            group = rects.groups[g].parent;
        }
    }

    /// The node focus lands on when a move enters `group`: its last-focused
    /// member while that still exists inside it and is enabled, else its first
    /// enabled member.
    fn enter_group(&self, key: &str, rects: &FocusRectList, group: usize) -> Option<String> {
        let remembered = self
            .group_memory
            .get(key)
            .and_then(|members| members.get(&group))
            .and_then(|id| rects.rects.iter().position(|r| &r.id == id))
            .filter(|&r| !rects.rects[r].disabled && group_contains(rects, group, r));
        remembered
            .or_else(|| first_enabled_stop(rects, group))
            .map(|r| rects.rects[r].id.clone())
    }

    /// Ensure the active tree has a selected focus. On a stack change, restore the
    /// saved focus unless the tree sets `restoreOnReturn: false` (and the saved
    /// node still exists and is enabled), else select the tree's `initialFocus`
    /// (or the first focusable node). On a non-stack-change tick, initialize only
    /// if not yet initialized.
    fn ensure_initialized(&mut self, key: &str, rects: &FocusRectList, stack_changed: bool) {
        let entry = self.trees.entry(key.to_string()).or_default();
        // Restore applies to a key seen before: the app keys each pushed modal
        // instance separately, so a fresh push (even of a tree closed and
        // reopened this frame) is a new key with no saved focus.
        let restore_valid = rects.restore_on_return
            && entry
                .focused
                .as_ref()
                .is_some_and(|f| rects.rects.iter().any(|r| &r.id == f && !r.disabled));

        if stack_changed {
            if restore_valid {
                // Keep the saved focus — nothing to do.
                entry.initialized = true;
            } else {
                let initial = initial_focus_id(rects);
                entry.focused = initial;
                entry.initialized = true;
            }
        } else if !entry.initialized {
            entry.focused = initial_focus_id(rects);
            entry.initialized = true;
        }
    }

    /// Forget saved focus for trees no longer on the stack, so per-instance
    /// keys do not accumulate.
    pub fn retain_trees(&mut self, alive: impl Fn(&str) -> bool) {
        self.trees.retain(|key, _| alive(key));
        self.group_memory.retain(|key, _| alive(key));
    }

    /// How many trees hold saved focus.
    pub fn tree_count(&self) -> usize {
        self.trees.len()
    }

    /// The node focused in tree `key`: its live focus while the tree is on
    /// top, the focus saved for its return while another tree covers it.
    pub fn focused_in(&self, key: &str) -> Option<&str> {
        self.focused_id(key)
    }

    /// The focused node id for `key`, if any.
    fn focused_id(&self, key: &str) -> Option<&str> {
        self.trees.get(key).and_then(|t| t.focused.as_deref())
    }

    /// Set the focused node id for `key`.
    fn set_focused(&mut self, key: &str, id: Option<String>) {
        let entry = self.trees.entry(key.to_string()).or_default();
        entry.focused = id;
        entry.initialized = true;
    }

    /// Move focus one step in `dir` from the current node: a `focusNeighbors`
    /// override wins; else the governing group's policy resolves the target
    /// (`linear` by tree order with optional wrap, `spatial` by nearest center in
    /// the directional half-plane).
    fn move_focus(&mut self, key: &str, rects: &FocusRectList, dir: Dir) {
        let Some(current_id) = self.focused_id(key).map(str::to_string) else {
            // No focus yet: a direction selects the first focusable node.
            self.set_focused(key, initial_focus_id(rects));
            return;
        };
        let Some(current) = rects.rects.iter().find(|r| r.id == current_id) else {
            return;
        };

        // 1) Neighbor override wins — but never onto a disabled node:
        // a disabled target is unreachable, so the override is ignored and the
        // governing group policy resolves the move instead (which also skips it).
        if let Some(target) = neighbor_override(current, dir)
            && rects.rects.iter().any(|r| r.id == target && !r.disabled)
        {
            self.set_focused(key, Some(target.to_string()));
            return;
        }

        // 2) Governing group policy.
        let Some(group_idx) = current.group else {
            return;
        };
        // Each nested group is one candidate in its group, by its bounds. A
        // move the group cannot answer continues in the enclosing group,
        // escaping outward until a group answers or the root is reached.
        let Some(current_index) = rects.rects.iter().position(|r| r.id == current_id) else {
            return;
        };
        let mut origin = Candidate::Rect(current_index);
        let mut group = group_idx;
        loop {
            match step_from(rects, group, origin, dir) {
                Some(Candidate::Rect(r)) => {
                    self.set_focused(key, Some(rects.rects[r].id.clone()));
                    return;
                }
                Some(Candidate::Group(g)) => {
                    if let Some(id) = self.enter_group(key, rects, g) {
                        self.set_focused(key, Some(id));
                    }
                    return;
                }
                None => match rects.groups[group].parent {
                    Some(parent) => {
                        origin = Candidate::Group(group);
                        group = parent;
                    }
                    None => return,
                },
            }
        }
    }

    /// Next/prev linear step within the current node's group (tree order, wrap per
    /// the group's policy). Ignores neighbor overrides — next/prev is always the
    /// sequential traversal.
    fn step_linear(&mut self, key: &str, rects: &FocusRectList, delta: i32) {
        let Some(current_id) = self.focused_id(key).map(str::to_string) else {
            self.set_focused(key, initial_focus_id(rects));
            return;
        };
        let Some(current) = rects.rects.iter().find(|r| r.id == current_id) else {
            return;
        };
        let Some(group_idx) = current.group else {
            return;
        };
        let group = &rects.groups[group_idx];
        if let Some(next) = linear_index_step(rects, group, &current_id, delta, group.wrap) {
            self.set_focused(key, Some(next));
        }
    }

    /// Activate the adjacent tab in the top tree's tablist and move focus to it,
    /// wrapping and skipping disabled tabs. The tablist holding focus
    /// wins, else the first. With no tab selected, forward picks the first tab
    /// and back the last; a lone enabled tab takes focus without activating. A
    /// tree with no tablist steps Next/Prev instead.
    fn step_tab(
        &mut self,
        key: &str,
        rects: &FocusRectList,
        delta: i32,
        pending: &mut Option<usize>,
        result: &mut FocusTickResult,
    ) {
        let focused_tablist = self
            .focused_id(key)
            .and_then(|id| rects.rects.iter().find(|r| r.id == id))
            .and_then(|r| r.tablist);
        let Some(tablist) =
            focused_tablist.or_else(|| rects.rects.iter().filter_map(|r| r.tablist).min())
        else {
            self.step_linear(key, rects, delta);
            return;
        };
        let tabs: Vec<usize> = (0..rects.rects.len())
            .filter(|&i| rects.rects[i].tablist == Some(tablist))
            .collect();
        let enabled = |i: usize| !rects.rects[i].disabled;
        let enabled_count = tabs.iter().filter(|&&i| enabled(i)).count();
        if enabled_count == 0 {
            return;
        }
        if enabled_count == 1 {
            let only = tabs
                .iter()
                .copied()
                .find(|&i| enabled(i))
                .unwrap_or(tabs[0]);
            self.set_focused(key, Some(rects.rects[only].id.clone()));
            return;
        }
        let current = pending.or_else(|| {
            tabs.iter()
                .copied()
                .find(|&i| rects.rects[i].selected.is_some_and(|s| s > 0.5))
        });
        let next = match current.and_then(|cur| tabs.iter().position(|&i| i == cur)) {
            None => {
                let mut order = tabs.iter().copied().filter(|&i| enabled(i));
                if delta > 0 {
                    order.next()
                } else {
                    order.next_back()
                }
            }
            Some(position) => {
                let len = tabs.len() as i32;
                let mut raw = position as i32;
                let mut found = None;
                for _ in 0..len {
                    raw = (raw + delta).rem_euclid(len);
                    if enabled(tabs[raw as usize]) {
                        found = Some(tabs[raw as usize]);
                        break;
                    }
                }
                found
            }
        };
        let Some(next) = next else {
            return;
        };
        *pending = Some(next);
        let id = rects.rects[next].id.clone();
        self.set_focused(key, Some(id.clone()));
        result.activations.push(id);
    }

    /// Arm the hold-to-repeat clock for a direction pressed this tick, at the
    /// cadence of the group focus is in now.
    fn arm_repeat(&mut self, key: &str, rects: &FocusRectList, dir: Dir) {
        self.repeat = Some(RepeatClock::armed(dir, self.repeat_policy(key, rects)));
    }

    /// Advance the hold-to-repeat clock on a tick with no directional press. Once
    /// the initial delay, then each interval, elapses it fires: a focused slider
    /// that captures the held direction steps, anything else moves focus.
    fn advance_repeat(
        &mut self,
        key: &str,
        rects: &FocusRectList,
        dt: f32,
        writes: &mut Vec<SliderWrite>,
    ) {
        let Some(clock) = self.repeat.as_mut() else {
            return;
        };
        clock.held += dt;
        if !clock.timer.advance(dt) {
            return;
        }
        let dir = clock.dir;
        let multiplier = clock.slider_multiplier();
        if !self.repeat_slider_step(key, rects, dir, multiplier, writes) {
            self.move_focus(key, rects, dir);
        }
    }

    /// The focused node's group repeat cadence; the engine default where the
    /// group authors none. An authored zero delay still never repeats.
    fn repeat_policy(&self, key: &str, rects: &FocusRectList) -> RepeatPolicy {
        self.focused_id(key)
            .and_then(|id| rects.rects.iter().find(|r| r.id == id))
            .and_then(|r| r.group)
            .and_then(|g| rects.groups[g].repeat)
            .unwrap_or(ENGINE_DEFAULT_REPEAT)
    }

    /// Clear the hold-to-repeat clock — called when the held direction releases
    /// (the app observes the directional key/stick return and drives release).
    pub fn release_repeat(&mut self) {
        self.repeat = None;
    }

    /// A confirm landed on the focused node: arm the activation-repeat clock when
    /// it is a `repeatOnHold` button, else clear it, so other confirms stay
    /// single-fire.
    fn arm_confirm_repeat(&mut self, key: &str, rects: &FocusRectList) {
        self.confirm_repeat = self.focused_button_repeat(key, rects).and_then(|policy| {
            let clock = ConfirmRepeatClock {
                timer: RepeatTimer::armed(policy.initial_delay_ms, policy.interval_ms),
            };
            Some((self.focused_id(key)?.to_string(), clock))
        });
    }

    /// Advance the activation-repeat clock on a tick with no confirm press; the
    /// button to activate again when it fires. Focus leaving that button ends the
    /// repeat, so a held confirm never activates a node it was not pressed on.
    fn advance_confirm_repeat(&mut self, key: &str, dt: f32) -> Option<String> {
        let (button, _) = self.confirm_repeat.as_ref()?;
        if self.focused_id(key) != Some(button.as_str()) {
            self.confirm_repeat = None;
            return None;
        }
        let (button, clock) = self.confirm_repeat.as_mut()?;
        clock.timer.advance(dt).then(|| button.clone())
    }

    /// A text shortcut activated `key_id`: arm its hold-to-repeat when that key
    /// authors `repeatOnHold`, so a held shortcut repeats as the held key does.
    pub fn arm_shortcut_repeat(&mut self, key_id: &str, rects: &FocusRectList) {
        self.shortcut_repeat = rects
            .rects
            .iter()
            .find(|r| r.id == key_id)
            .and_then(|r| match &r.interaction {
                Some(NodeInteraction::Button { repeat_on_hold, .. }) => *repeat_on_hold,
                _ => None,
            })
            .map(|policy| {
                (
                    key_id.to_string(),
                    ConfirmRepeatClock {
                        timer: RepeatTimer::armed(policy.initial_delay_ms, policy.interval_ms),
                    },
                )
            });
    }

    /// Advance a held text shortcut's repeat; the key to activate again when
    /// it fires this tick.
    pub fn advance_shortcut_repeat(&mut self, dt: f32) -> Option<String> {
        let (key_id, clock) = self.shortcut_repeat.as_mut()?;
        clock.timer.advance(dt).then(|| key_id.clone())
    }

    /// Clear the shortcut repeat — the held shortcut input released.
    pub fn release_shortcut_repeat(&mut self) {
        self.shortcut_repeat = None;
    }

    /// Clear the activation-repeat clock — called when the held confirm releases
    /// (the app observes the confirm key/button return and drives release, mirroring
    /// [`release_repeat`] for directional nav).
    pub fn release_confirm_repeat(&mut self) {
        self.confirm_repeat = None;
    }

    /// The `repeat_on_hold` policy of the focused node when it is a `button`
    /// carrying one, else `None`. Drives whether a held confirm arms the
    /// activation-repeat clock.
    fn focused_button_repeat(&self, key: &str, rects: &FocusRectList) -> Option<RepeatPolicy> {
        let focused = self.focused_id(key)?;
        let rect = rects.rects.iter().find(|r| r.id == focused)?;
        match &rect.interaction {
            Some(NodeInteraction::Button { repeat_on_hold, .. }) => *repeat_on_hold,
            _ => None,
        }
    }
}
