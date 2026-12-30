// Engine controls panel: `ui.openControls`, the rows built from the effective
// table, the capture prompt and its raw-input intake, conflict and refusal
// dialogs, reset, and the saved player rows.
// See: context/lib/input.md §2 · context/lib/player_options.md §6 · context/lib/ui.md §4.1

use std::collections::HashMap;

use postretro_ui::actions::ControlsAction;
use postretro_ui::demo::{CONTROLS_CAPTURE_NAME, CONTROLS_DIALOG_NAME, CONTROLS_PANEL_NAME};
use postretro_ui::descriptor::AnchoredTree;
use postretro_ui::modal_stack::ModalInstance;
use serde_json::{Value, json};

use crate::input::{
    ActivatorKind, AuthorLayer, BindingCapture, CaptureTarget, Command, CommandContext,
    DeviceClass, EffectiveTable, PhysicalInput, PlayerLayer, RebindProposal, Relevance,
    check_player_layer, input_label, input_name, propose_rebind, reset_command,
};
use crate::*;

/// Slots each device class shows at least, so an unbound command still offers
/// a primary and a secondary binding.
const MIN_SLOTS: usize = 2;

/// The panel's live state: the open capture prompt, a conflicting binding
/// awaiting the player's answer, and what the pushed panel was built from.
#[derive(Debug, Default)]
pub(crate) struct ControlsPanelState {
    capture: Option<BindingCapture>,
    pending_replace: Option<PendingReplace>,
    /// The table generation and the device class the pushed panel shows. A
    /// change in either rebuilds it.
    built: Option<(u64, DeviceClass)>,
    /// The pushed panel's modal instance, whose focus a rebuild carries over,
    /// whether the panel is on top or a prompt or dialog covers it.
    instance: Option<ModalInstance>,
    /// The commands the pushed panel lists, in row order.
    listed: Vec<Command>,
    /// The row focus belonged to when a prompt closed because its command left
    /// the list; the next rebuild focuses the nearest remaining row.
    focus_anchor: Option<Command>,
    /// Whether a pad was connected last frame while a gamepad prompt is open,
    /// so the prompt closes when the pad goes away.
    pad_was_connected: bool,
}

/// A conflict dialog's replace, kept until the player answers: the layer it
/// applies and the binding it adds, both checked again on the answer.
#[derive(Debug)]
struct PendingReplace {
    player: PlayerLayer,
    command: Command,
    class: DeviceClass,
    input: PhysicalInput,
}

/// One listed command: its presentation and its effective inputs per class.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ControlsRow {
    pub(crate) command: Command,
    pub(crate) label: String,
    pub(crate) category: String,
    /// Keyboard-and-mouse inputs, then gamepad inputs, each in slot order,
    /// with the activator each binding uses.
    pub(crate) inputs: [Vec<(PhysicalInput, ActivatorKind)>; 2],
    /// Per class, as `inputs`: a player binding took an input this command
    /// would otherwise have there.
    pub(crate) displaced: [bool; 2],
}

impl ControlsPanelState {
    /// Offer a raw press to an open capture prompt. The caller checked the
    /// prompt is the active tree (`Session::capture_prompt_is_active`).
    pub(crate) fn offer_press(&mut self, input: PhysicalInput) {
        if let Some(capture) = self.capture.as_mut() {
            capture.offer_press(input);
        }
    }
}

fn class_index(class: DeviceClass) -> usize {
    match class {
        DeviceClass::KeyboardMouse => 0,
        DeviceClass::Gamepad => 1,
    }
}

fn class_from_key(key: &str) -> Option<DeviceClass> {
    DeviceClass::ALL
        .into_iter()
        .find(|class| class.settings_key() == key)
}

fn class_label(class: DeviceClass) -> &'static str {
    match class {
        DeviceClass::KeyboardMouse => "Keyboard and mouse",
        DeviceClass::Gamepad => "Gamepad",
    }
}

/// The label a command shows: the author's, else its ID in words.
pub(crate) fn command_label(author: &AuthorLayer, command: Command) -> String {
    author
        .presentation
        .get(&command)
        .and_then(|p| p.label.clone())
        .unwrap_or_else(|| {
            let mut label = command.id().replace('_', " ");
            if let Some(initial) = label.get_mut(..1) {
                initial.make_ascii_uppercase();
            }
            label
        })
}

fn command_category(author: &AuthorLayer, command: Command) -> String {
    author
        .presentation
        .get(&command)
        .and_then(|p| p.category.clone())
        .unwrap_or_else(|| match command.context() {
            CommandContext::Gameplay => "Gameplay".to_string(),
            CommandContext::Ui => "Menus".to_string(),
        })
}

/// The rows the panel lists: relevant commands only, ordered by the author's
/// `order`, then manifest order, then the engine's command order, and grouped
/// by category in the order each category first appears.
pub(crate) fn controls_rows(table: &EffectiveTable, author: &AuthorLayer) -> Vec<ControlsRow> {
    let mut commands: Vec<Command> = Command::ALL
        .into_iter()
        .filter(|command| table.relevance(*command) == Relevance::Relevant)
        .collect();
    let order = |command: &Command| {
        author
            .presentation
            .get(command)
            .and_then(|p| p.order)
            .unwrap_or(f64::MAX)
    };
    let manifest = |command: &Command| {
        author
            .manifest_order
            .iter()
            .position(|c| c == command)
            .unwrap_or(usize::MAX)
    };
    commands.sort_by(|a, b| {
        order(a)
            .total_cmp(&order(b))
            .then(manifest(a).cmp(&manifest(b)))
    });
    let rows: Vec<ControlsRow> = commands
        .into_iter()
        .map(|command| {
            let inputs = DeviceClass::ALL.map(|class| {
                table
                    .entries()
                    .iter()
                    .filter(|e| e.command == command && e.class == class)
                    .map(|e| (e.input, e.activator.kind))
                    .collect()
            });
            ControlsRow {
                command,
                label: command_label(author, command),
                category: command_category(author, command),
                inputs,
                displaced: DeviceClass::ALL
                    .map(|class| table.displaced().contains(&(command, class))),
            }
        })
        .collect();
    // Stable grouping: each category keeps its rows' order and sits where its
    // first row did.
    let mut categories: Vec<String> = Vec::new();
    for row in &rows {
        if !categories.contains(&row.category) {
            categories.push(row.category.clone());
        }
    }
    categories
        .iter()
        .flat_map(|category| rows.iter().filter(move |row| &row.category == category))
        .cloned()
        .collect()
}

fn activator_suffix(kind: ActivatorKind) -> &'static str {
    match kind {
        ActivatorKind::Press => "",
        ActivatorKind::Release => " (RELEASE)",
        ActivatorKind::Tap => " (TAP)",
        ActivatorKind::Hold => " (HOLD)",
    }
}

/// A slot button's id.
pub(crate) fn slot_id(command: Command, class: DeviceClass, slot: usize) -> String {
    format!("ctl_{}_{}_{slot}", command.id(), class.settings_key())
}

/// A command's RESET button id.
fn reset_id(command: Command) -> String {
    format!("ctl_{}_reset", command.id())
}

/// The command of a row stop among `listed`, and its slot on either class
/// (`None` for its RESET). `None` for a stop outside the rows.
fn row_stop(id: &str, listed: &[Command]) -> Option<(Command, Option<usize>)> {
    listed.iter().find_map(|&command| {
        let rest = id.strip_prefix(&format!("ctl_{}_", command.id()))?;
        if rest == "reset" {
            return Some((command, None));
        }
        let slot = DeviceClass::ALL.into_iter().find_map(|class| {
            rest.strip_prefix(class.settings_key())?
                .strip_prefix('_')?
                .parse()
                .ok()
        })?;
        Some((command, Some(slot)))
    })
}

/// Theme spacing tokens (`ui.md` §2), so a mod's theme spaces these panels the
/// way it spaces its own.
const GAP: &str = "m";
const PADDING: &str = "l";
const BUTTON_GAP: &str = "l";

/// Font sizes, on the scale the shipped menus use. A category heading reads a
/// step above the rows it heads.
const TITLE_SIZE: f32 = 22.0;
const HEADING_SIZE: f32 = 16.0;
const BODY_SIZE: f32 = 16.0;
const DETAIL_SIZE: f32 = 14.0;

fn text(content: &str, size: f32) -> Value {
    json!({ "kind": "text", "content": content, "fontSize": size, "color": "ok", "font": "mono" })
}

fn button(id: &str, label: &str, on_press: &str) -> Value {
    json!({ "kind": "button", "id": id, "label": label, "onPress": on_press })
}

fn spacer() -> Value {
    json!({ "kind": "spacer", "flexGrow": 0.0 })
}

fn tree(initial_focus: Option<&str>, children: Vec<Value>) -> AnchoredTree {
    let mut value = json!({
        "anchor": "center",
        "offset": [0.0, 0.0],
        "captureMode": "capture",
        "root": {
            "kind": "vstack",
            "gap": GAP,
            "padding": PADDING,
            "align": "start",
            "fill": "panel.default",
            "focus": { "policy": "linear" },
            "children": children,
        },
    });
    if let Some(focus) = initial_focus {
        value["initialFocus"] = json!(focus);
    }
    serde_json::from_value(value).expect("engine controls descriptor is well formed")
}

/// Id of the shell's row grid, which the engine fills.
const ROWS_GRID_ID: &str = "controlsRows";
/// Id of the shell's caption naming the device class the rows show.
const DEVICE_CAPTION_ID: &str = "controlsDevice";
/// Id of the shell's note explaining the displaced flag; dropped when no row
/// carries the flag.
const DISPLACED_NOTE_ID: &str = "controlsDisplacedNote";

/// Columns of the row grid besides the slots: the command's label and Reset.
const LABEL_AND_RESET_COLS: usize = 2;

/// The slots each class shows on every row: the most any row binds, and at
/// least `MIN_SLOTS`, so no binding is ever out of the player's reach.
fn slot_counts(rows: &[ControlsRow]) -> [usize; 2] {
    DeviceClass::ALL.map(|class| {
        rows.iter()
            .map(|row| row.inputs[class_index(class)].len())
            .max()
            .unwrap_or(0)
            .max(MIN_SLOTS)
    })
}

/// The caption under the title: the class the rows show, and how to see the
/// other one.
fn device_caption(class: DeviceClass) -> String {
    let other = match class {
        DeviceClass::KeyboardMouse => "a gamepad to see its",
        DeviceClass::Gamepad => "the keyboard or mouse to see their",
    };
    format!("{} \u{b7} Use {other} bindings", class_label(class))
}

/// The grid cells for the rows: a heading row per category, then one row per
/// command — its label, one button per slot on `class`, and Reset. The other
/// class's slots show once the player uses that device.
fn row_cells(rows: &[ControlsRow], class: DeviceClass) -> Vec<Value> {
    let slots = slot_counts(rows)[class_index(class)];
    let cols = slots + LABEL_AND_RESET_COLS;

    let mut cells = Vec::new();
    let mut category = None;
    for row in rows {
        if category != Some(&row.category) {
            category = Some(&row.category);
            cells.push(text(&row.category, HEADING_SIZE));
            cells.extend((1..cols).map(|_| spacer()));
        }
        let marker = if row.displaced[class_index(class)] {
            " !"
        } else {
            ""
        };
        cells.push(text(&format!("{}{marker}", row.label), DETAIL_SIZE));
        for slot in 0..slots {
            let label = match row.inputs[class_index(class)].get(slot) {
                Some((input, kind)) => {
                    format!("{}{}", input_label(*input), activator_suffix(*kind))
                }
                None => "---".to_string(),
            };
            cells.push(button(
                &slot_id(row.command, class, slot),
                &label,
                &format!(
                    "{}capture.{}.{}.{slot}",
                    postretro_ui::actions::CONTROLS_ACTION_PREFIX,
                    row.command.id(),
                    class.settings_key()
                ),
            ));
        }
        cells.push(button(
            &reset_id(row.command),
            "Reset",
            &format!(
                "{}reset.{}",
                postretro_ui::actions::CONTROLS_ACTION_PREFIX,
                row.command.id()
            ),
        ));
    }
    cells
}

/// The widget object `id` under `node`, depth first.
fn find_widget<'a>(node: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    if node.get("id").and_then(Value::as_str) == Some(id) {
        return Some(node);
    }
    let children = node.get_mut("children")?.as_array_mut()?;
    children.iter_mut().find_map(|child| find_widget(child, id))
}

/// Drop the widget `id` from whichever container holds it.
fn remove_widget(node: &mut Value, id: &str) -> bool {
    let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) else {
        return false;
    };
    let before = children.len();
    children.retain(|child| child.get("id").and_then(Value::as_str) != Some(id));
    before != children.len() || children.iter_mut().any(|child| remove_widget(child, id))
}

/// The controls panel: the `core/ui/controlsPanel.json` shell with its row
/// grid filled from `rows` for `class`, the device class the player used
/// last. `initial_focus` overrides the first row's first slot. A shell with
/// no row grid is drawn as authored, with a warning.
pub(crate) fn build_controls_panel(
    shell: &AnchoredTree,
    rows: &[ControlsRow],
    class: DeviceClass,
    initial_focus: Option<&str>,
) -> AnchoredTree {
    let mut value = serde_json::to_value(shell).expect("a descriptor serializes");
    match find_widget(&mut value["root"], ROWS_GRID_ID) {
        Some(grid) => {
            grid["cols"] = json!(slot_counts(rows)[class_index(class)] + LABEL_AND_RESET_COLS);
            grid["children"] = Value::Array(row_cells(rows, class));
        }
        None => log::warn!(
            "[UI] the controls panel shell has no `{ROWS_GRID_ID}` grid; its rows are not shown"
        ),
    }
    if let Some(caption) = find_widget(&mut value["root"], DEVICE_CAPTION_ID) {
        caption["content"] = json!(device_caption(class));
    }
    if !rows.iter().any(|row| row.displaced[class_index(class)]) {
        remove_widget(&mut value["root"], DISPLACED_NOTE_ID);
    }
    let first = rows.first().map(|row| slot_id(row.command, class, 0));
    if let Some(focus) = initial_focus.map(str::to_string).or(first) {
        value["initialFocus"] = json!(focus);
    }
    serde_json::from_value(value).expect("the filled controls panel is well formed")
}

/// The capture prompt. It has no focus stops: every input it sees is captured,
/// and a press of the other device class cancels it.
pub(crate) fn build_capture_prompt(
    label: &str,
    target: CaptureTarget,
    current: Option<PhysicalInput>,
) -> AnchoredTree {
    let mut children = vec![
        text(&format!("Press an input for {label}"), TITLE_SIZE),
        text(
            &format!(
                "{} slot {}",
                class_label(target.class),
                target.slot.saturating_add(1)
            ),
            BODY_SIZE,
        ),
    ];
    children.push(text(
        &match current {
            Some(input) => format!("Press {} again to keep it", input_label(input)),
            None => "Reset returns this command to its defaults".to_string(),
        },
        DETAIL_SIZE,
    ));
    children.push(text(
        match target.class {
            DeviceClass::Gamepad => "Press any key to cancel",
            DeviceClass::KeyboardMouse => "Press a gamepad button to cancel",
        },
        DETAIL_SIZE,
    ));
    tree(None, children)
}

fn dialog(lines: &[String], buttons: Vec<Value>, initial_focus: &str) -> AnchoredTree {
    let mut children: Vec<Value> = lines.iter().map(|line| text(line, BODY_SIZE)).collect();
    children.push(json!({
        "kind": "hstack",
        "gap": BUTTON_GAP,
        "padding": 0.0,
        "align": "start",
        "children": buttons,
    }));
    tree(Some(initial_focus), children)
}

/// Asks whether a conflicting binding takes its input from the commands that
/// hold it. Keeping the current bindings is the safe choice.
pub(crate) fn build_conflict_dialog(input: PhysicalInput, holders: &[String]) -> AnchoredTree {
    dialog(
        &[
            format!("{} also drives {}", input_label(input), holders.join(", ")),
            "Replace takes it from them".to_string(),
        ],
        vec![
            button(
                "ctl_keep",
                "Keep current",
                &format!("{}keep", postretro_ui::actions::CONTROLS_ACTION_PREFIX),
            ),
            button(
                "ctl_replace",
                "Replace",
                &format!("{}replace", postretro_ui::actions::CONTROLS_ACTION_PREFIX),
            ),
        ],
        "ctl_keep",
    )
}

/// Explains a binding the guard refused.
pub(crate) fn build_refusal_dialog(unbound: &str, class: DeviceClass) -> AnchoredTree {
    dialog(
        &[
            format!(
                "{unbound} would have no {} binding",
                class_label(class).to_ascii_lowercase()
            ),
            "Confirm, Cancel and Menu always keep one".to_string(),
        ],
        vec![button(
            "ctl_ok",
            "OK",
            postretro_ui::actions::CLOSE_DIALOG_ACTION,
        )],
        "ctl_ok",
    )
}

/// The saved text of each player row, keyed by command and class, slot for
/// slot with the player layer: `None` marks an element that is not a string.
pub(crate) type StoredRowText = HashMap<(Command, DeviceClass), Vec<Option<String>>>;

/// The saved rows a player-layer change writes: each changed row's input
/// names, or `None` to remove a row so the command follows the author again.
/// Ordered by command and class so saves are deterministic.
///
/// An unreadable slot (`None` in the layer) writes back the text it was
/// loaded from, found in `stored` as the matching unreadable slot of the old
/// row (`unreadable_text`), so a newer build's input name survives and the
/// reloaded row matches this session's. An element that was not a string has
/// no text and writes `""`, which reloads as the same unreadable slot.
pub(crate) fn changed_rows(
    old: &PlayerLayer,
    new: &PlayerLayer,
    stored: &StoredRowText,
) -> Vec<(DeviceClass, Command, Option<Vec<String>>)> {
    let mut keys: Vec<(Command, DeviceClass)> =
        old.rows.keys().chain(new.rows.keys()).copied().collect();
    keys.sort_by_key(|(command, class)| (command.id(), class.settings_key()));
    keys.dedup();
    keys.into_iter()
        .filter(|key| old.rows.get(key) != new.rows.get(key))
        .map(|key @ (command, class)| {
            let names = new.rows.get(&key).map(|row| {
                let mut unreadable = unreadable_text(
                    old.rows.get(&key).map(Vec::as_slice),
                    stored.get(&key).map(Vec::as_slice),
                    row,
                )
                .into_iter();
                row.iter()
                    .filter_map(|slot| match slot {
                        Some(input) => input_name(*input).map(str::to_string),
                        None => Some(unreadable.next().unwrap_or_default()),
                    })
                    .collect()
            });
            (class, command, names)
        })
        .collect()
}

/// The stored text each unreadable slot of `new` writes back, in order. A
/// rebind keeps an old row's unreadable slot in place, or moves it earlier
/// when a replace removes a readable slot before it; a capture into the slot
/// itself overwrites it in place. So each new unreadable slot takes the first
/// old one at or after its index that an earlier new slot did not take.
fn unreadable_text(
    old: Option<&[Option<PhysicalInput>]>,
    stored: Option<&[Option<String>]>,
    new: &[Option<PhysicalInput>],
) -> Vec<String> {
    let old_texts: Vec<(usize, Option<String>)> = match (old, stored) {
        (Some(old), Some(stored)) if old.len() == stored.len() => old
            .iter()
            .zip(stored)
            .enumerate()
            .filter(|(_, (slot, _))| slot.is_none())
            .map(|(index, (_, text))| (index, text.clone()))
            .collect(),
        _ => Vec::new(),
    };
    let mut next = 0;
    new.iter()
        .enumerate()
        .filter(|(_, slot)| slot.is_none())
        .map(|(index, _)| {
            let found = old_texts[next..]
                .iter()
                .position(|(old_index, _)| *old_index >= index);
            match found {
                Some(offset) => {
                    let text = old_texts[next + offset].1.clone();
                    next += offset + 1;
                    text.unwrap_or_default()
                }
                None => String::new(),
            }
        })
        .collect()
}

impl crate::session::Session {
    /// Whether the capture prompt is the active tree: every raw input goes to
    /// it, and none reaches nav, the menu toggle, or gameplay.
    pub(crate) fn capture_prompt_is_active(&self) -> bool {
        self.controls.capture.is_some()
            && self.modal_stack.active_name() == Some(CONTROLS_CAPTURE_NAME)
    }

    /// Offer a raw press to the active capture prompt. Returns whether the
    /// prompt took it, in which case the caller routes it nowhere else.
    pub(crate) fn offer_capture_press(&mut self, input: PhysicalInput) -> bool {
        if !self.capture_prompt_is_active() {
            return false;
        }
        if let Some(capture) = self.controls.capture.as_mut() {
            capture.offer_press(input);
        }
        true
    }

    /// Offer raw mouse motion to the active capture prompt.
    pub(crate) fn offer_capture_mouse_motion(&mut self, dx: f64, dy: f64) {
        if self.capture_prompt_is_active()
            && let Some(capture) = self.controls.capture.as_mut()
        {
            capture.offer_mouse_motion(dx, dy);
        }
    }

    /// Close the capture prompt without binding anything.
    pub(crate) fn abandon_capture(&mut self) {
        if self.controls.capture.take().is_some() {
            pop_named(&mut self.modal_stack, CONTROLS_CAPTURE_NAME);
        }
    }

    /// Whether any gamepad is connected now.
    fn pad_connected(&self) -> bool {
        self.gamepad_system
            .as_ref()
            .is_some_and(crate::input::gamepad::GamepadSystem::any_connected)
    }

    /// Close an open gamepad prompt when the pad goes away mid-capture: its
    /// slot can take nothing until a pad returns. `pad_connected` reports
    /// whether any pad is connected this frame; it runs only while a gamepad
    /// prompt is open, so no other frame pays for the query.
    pub(crate) fn track_capture_pad(&mut self, pad_connected: impl FnOnce(&Self) -> bool) {
        let Some(target) = self.controls.capture.as_ref().map(BindingCapture::target) else {
            return;
        };
        if target.class != DeviceClass::Gamepad {
            return;
        }
        let pad_connected = pad_connected(self);
        if self.controls.pad_was_connected && !pad_connected {
            self.abandon_capture();
        }
        self.controls.pad_was_connected = pad_connected;
    }
}

/// The engine shell the panel fills (`core/ui/controlsPanel.json`). Its name
/// is reserved, so only the engine tier holds it.
fn controls_shell(stack: &postretro_ui::modal_stack::ModalStack) -> Option<AnchoredTree> {
    let shell = stack
        .resolve_with_tier(CONTROLS_PANEL_NAME)
        .map(|(_, tree)| tree.clone());
    if shell.is_none() {
        log::warn!("[UI] ui.openControls: the controls panel shell is not registered");
    }
    shell
}

/// Pop `name` when it is the top tree.
fn pop_named(stack: &mut postretro_ui::modal_stack::ModalStack, name: &str) {
    if stack.active_name() == Some(name) {
        stack.pop();
    }
}

impl App {
    /// `ui.openControls`: push the engine panel over whatever shows. A panel
    /// already on the stack is not pushed twice.
    pub(crate) fn open_controls_panel(&mut self) {
        self.refresh_effective_bindings();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if session.modal_stack.contains_pushed(CONTROLS_PANEL_NAME) {
            return;
        }
        let Some(shell) = controls_shell(&session.modal_stack) else {
            return;
        };
        let class = session.device_family.current().class();
        let rows = controls_rows(session.bindings.table(), session.bindings.author());
        let panel = build_controls_panel(&shell, &rows, class, None);
        session.controls.listed = rows.iter().map(|row| row.command).collect();
        session.controls.built = Some((session.bindings.generation(), class));
        session.modal_stack.push(CONTROLS_PANEL_NAME, panel);
        session.controls.instance = session.modal_stack.active_instance();
    }

    /// A `ui.controls.*` action from the panel or its dialogs.
    pub(crate) fn apply_controls_action(&mut self, action: ControlsAction<'_>) {
        match action {
            ControlsAction::Capture {
                command,
                class,
                slot,
            } => {
                let (Some(command), Some(class)) =
                    (Command::from_id(command), class_from_key(class))
                else {
                    log::warn!("[UI] ui.controls.capture: no command `{command}` on `{class}`");
                    return;
                };
                self.open_capture_prompt(CaptureTarget {
                    command,
                    class,
                    slot,
                });
            }
            ControlsAction::Reset { command } => {
                let Some(command) = Command::from_id(command) else {
                    log::warn!("[UI] ui.controls.reset: no command `{command}`");
                    return;
                };
                let Some(session) = self.session.as_ref() else {
                    return;
                };
                let bindings = &session.bindings;
                let proposal = reset_command(
                    bindings.table(),
                    bindings.author(),
                    bindings.player(),
                    bindings.facts(),
                    bindings.swap_confirm_cancel(),
                    command,
                );
                self.apply_checked_layer(proposal);
            }
            // Defaults alone always keep the guard: author validation falls a
            // guarded command back to the engine default.
            ControlsAction::ResetAll => self.apply_player_layer(PlayerLayer::default()),
            ControlsAction::Replace => {
                let Some(session) = self.session.as_mut() else {
                    return;
                };
                let pending = session.controls.pending_replace.take();
                pop_named(&mut session.modal_stack, CONTROLS_DIALOG_NAME);
                let Some(pending) = pending else {
                    return;
                };
                // The table may have changed (a hot reload) since the dialog
                // asked, so the replace is checked against the guard again,
                // the new binding landing behind a given-back default included.
                let bindings = &session.bindings;
                let proposal = check_player_layer(
                    bindings.table(),
                    bindings.author(),
                    pending.player,
                    bindings.facts(),
                    bindings.swap_confirm_cancel(),
                    Some((pending.command, pending.class, pending.input)),
                );
                self.apply_checked_layer(proposal);
            }
            ControlsAction::Keep => {
                if let Some(session) = self.session.as_mut() {
                    session.controls.pending_replace = None;
                    pop_named(&mut session.modal_stack, CONTROLS_DIALOG_NAME);
                }
            }
        }
    }

    /// Apply a checked player layer, or explain a guard refusal.
    fn apply_checked_layer(&mut self, proposal: RebindProposal) {
        match proposal {
            RebindProposal::Clean { player } => self.apply_player_layer(player),
            RebindProposal::Refused { unbound, class } => {
                let Some(session) = self.session.as_mut() else {
                    return;
                };
                let label = command_label(session.bindings.author(), unbound);
                session
                    .modal_stack
                    .push(CONTROLS_DIALOG_NAME, build_refusal_dialog(&label, class));
            }
            // A reset or a checked replace never raises a new question.
            RebindProposal::Conflict { .. } | RebindProposal::Unchanged => {}
        }
    }

    fn open_capture_prompt(&mut self, target: CaptureTarget) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let table = session.bindings.table();
        if table.relevance(target.command) != Relevance::Relevant {
            return;
        }
        // Only a slot the panel shows can be captured, whatever an action
        // string names.
        let rows = controls_rows(table, session.bindings.author());
        if target.slot >= slot_counts(&rows)[class_index(target.class)] {
            log::warn!(
                "[UI] ui.controls.capture: `{}` shows no slot {} on {}",
                target.command.id(),
                target.slot,
                target.class.settings_key()
            );
            return;
        }
        let current = table
            .inputs(target.command, target.class)
            .get(target.slot)
            .copied();
        let label = command_label(session.bindings.author(), target.command);
        session.controls.pad_was_connected = session.pad_connected();
        // Wheel travel from before the prompt never counts toward a notch.
        session.input_system.reset_capture_wheel();
        session.controls.capture = Some(BindingCapture::new(target));
        session.modal_stack.push(
            CONTROLS_CAPTURE_NAME,
            build_capture_prompt(&label, target, current),
        );
    }

    /// Per frame, after the frame's activations: close a prompt whose command
    /// became irrelevant, resolve a captured input, and rebuild the
    /// pushed panel when the effective table changed.
    pub(crate) fn update_controls_panel(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        // A prompt or dialog closed by any other path drops its state.
        if !session.modal_stack.contains_pushed(CONTROLS_CAPTURE_NAME) {
            session.controls.capture = None;
        }
        if !session.modal_stack.contains_pushed(CONTROLS_DIALOG_NAME) {
            session.controls.pending_replace = None;
        }
        if let Some(target) = session
            .controls
            .capture
            .as_ref()
            .map(BindingCapture::target)
            && session.bindings.table().relevance(target.command) != Relevance::Relevant
        {
            session.controls.focus_anchor = Some(target.command);
            session.abandon_capture();
        }
        session.track_capture_pad(crate::session::Session::pad_connected);
        self.resolve_binding_capture();
        self.rebuild_controls_panel();
    }

    fn resolve_binding_capture(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !session.capture_prompt_is_active() {
            return;
        }
        let Some(capture) = session.controls.capture.as_mut() else {
            return;
        };
        let target = capture.target();
        let cancelled = capture.cancelled();
        let candidate = capture.take_candidate();
        if cancelled {
            session.abandon_capture();
            return;
        }
        let Some(input) = candidate else {
            return;
        };
        session.abandon_capture();
        let bindings = &session.bindings;
        let proposal = propose_rebind(
            bindings.table(),
            bindings.author(),
            bindings.player(),
            bindings.facts(),
            bindings.swap_confirm_cancel(),
            target.command,
            target.class,
            target.slot,
            input,
        );
        match proposal {
            RebindProposal::Unchanged => {}
            RebindProposal::Clean { player } => self.apply_player_layer(player),
            RebindProposal::Conflict { with, replace } => {
                let holders: Vec<String> = with
                    .iter()
                    .map(|command| command_label(session.bindings.author(), *command))
                    .collect();
                session.controls.pending_replace = Some(PendingReplace {
                    player: replace,
                    command: target.command,
                    class: target.class,
                    input,
                });
                session
                    .modal_stack
                    .push(CONTROLS_DIALOG_NAME, build_conflict_dialog(input, &holders));
            }
            RebindProposal::Refused { unbound, class } => {
                let label = command_label(session.bindings.author(), unbound);
                session
                    .modal_stack
                    .push(CONTROLS_DIALOG_NAME, build_refusal_dialog(&label, class));
            }
        }
    }

    /// Replace the pushed panel's descriptor when the table changed since it
    /// was built, or the player switched device class. Focus on a row that
    /// left the list moves to the nearest row that remains; focus on a slot
    /// moves to the same slot of the class now shown.
    fn rebuild_controls_panel(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let class = session.device_family.current().class();
        let built = (session.bindings.generation(), class);
        if !session.modal_stack.contains_pushed(CONTROLS_PANEL_NAME)
            || session.controls.built == Some(built)
        {
            return;
        }
        let rows = controls_rows(session.bindings.table(), session.bindings.author());
        let listed: Vec<Command> = rows.iter().map(|row| row.command).collect();
        let slots = slot_counts(&rows)[class_index(class)];
        // The panel's live focus while it is on top, its saved focus while a
        // prompt or dialog covers it: the focus engine lands on the descriptor's
        // initial focus when that stop is gone from the rebuilt panel.
        let stop = session
            .controls
            .instance
            .map(|instance| crate::session::modal_focus_key(CONTROLS_PANEL_NAME, instance))
            .and_then(|key| session.ui_focus.focused_in(&key).map(str::to_string))
            .and_then(|id| row_stop(&id, &session.controls.listed));
        let anchor = session
            .controls
            .focus_anchor
            .take()
            .or(stop.map(|(command, _)| command));
        let old = &session.controls.listed;
        let nearest = anchor
            .filter(|command| !listed.contains(command))
            .and_then(|command| old.iter().position(|c| *c == command))
            .and_then(|index| {
                old[index..]
                    .iter()
                    .chain(old[..index].iter().rev())
                    .find(|command| listed.contains(command))
            })
            .map(|command| slot_id(*command, class, 0));
        let initial_focus = nearest.or_else(|| {
            let (command, slot) = stop?;
            Some(match slot {
                Some(slot) if slot < slots => slot_id(command, class, slot),
                Some(_) => slot_id(command, class, 0),
                None => reset_id(command),
            })
        });
        let Some(shell) = controls_shell(&session.modal_stack) else {
            return;
        };
        let panel = build_controls_panel(&shell, &rows, class, initial_focus.as_deref());
        session
            .modal_stack
            .replace_pushed_descriptor(CONTROLS_PANEL_NAME, &panel);
        session.controls.listed = listed;
        session.controls.built = Some(built);
    }

    /// Install a new player layer: save the rows that changed under the
    /// committed mod id, rebuild the table, and refresh the panel.
    pub(crate) fn apply_player_layer(&mut self, player: PlayerLayer) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if let Some((mod_id, _)) = session.scripting.script_runtime.committed_mod_identity() {
            let mod_id = mod_id.to_string();
            let stored: StoredRowText = session
                .player_options
                .game_binding_rows(&mod_id)
                .into_iter()
                .filter_map(|row| {
                    let command = Command::from_id(&row.command_id)?;
                    let class = class_from_key(&row.class_key)?;
                    Some(((command, class), row.inputs))
                })
                .collect();
            for (class, command, names) in changed_rows(session.bindings.player(), &player, &stored)
            {
                session.player_options.set_game_binding_row(
                    &mod_id,
                    class.settings_key(),
                    command.id(),
                    names,
                );
            }
            session
                .options_bridge
                .schedule_save(session.settings_path.as_deref());
        }
        session.bindings.set_player_layer(player);
        self.refresh_effective_bindings();
        self.rebuild_controls_panel();
    }
}

#[cfg(test)]
#[path = "controls_panel_tests.rs"]
pub(crate) mod tests;
