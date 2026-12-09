// VM-agnostic resolution of the manifest's optional `input` block, shared by
// the QuickJS and Luau drains so both runtimes degrade and warn identically.
// The drains only classify raw VM values into `AuthoredValue`; every shape rule
// and warning lives here. Engine vocabulary is validated by the engine. The
// loading-screen manifest drains reuse the same `AuthoredValue` classifiers.
// See: context/lib/scripting.md §1 · context/lib/input.md §2

use super::{ModInputBinding, ModInputBlock, ModInputCommand, ModInputGlyphs};

/// Deepest container the drains classify, counting the block itself as depth
/// 0: `input` → `commands` → entry → device list → binding. Anything nested
/// deeper is never a valid field value, so it classifies as
/// [`AuthoredValue::Other`]; the cap also bounds recursion on cyclic values.
pub(crate) const MAX_INPUT_CONTAINER_DEPTH: usize = 4;

/// Longest list the drains classify: a JS array's `length`, or a Luau table's
/// largest integer key. Far above any authored list (the command set is under
/// a hundred). Checked before either drain allocates, so a huge length or
/// index costs nothing; a list past it classifies as [`AuthoredValue::Other`].
/// It bounds one list; [`MAX_AUTHORED_VALUES`] bounds the whole field.
pub(crate) const MAX_AUTHORED_LIST_LEN: usize = 4096;

/// Most values one drained manifest field may hold, counting every container
/// and leaf. The list cap bounds one list, not a tree: a list referenced from
/// many places is classified once per reference, so a few small aliased lists
/// could otherwise expand past any memory limit. Far above any authored field
/// (a full command set is a few thousand values).
pub(crate) const MAX_AUTHORED_VALUES: usize = 1 << 16;

/// The values one drained field may still classify; see
/// [`MAX_AUTHORED_VALUES`]. Shared by every level of one field's drain.
pub(crate) struct ValueBudget {
    remaining: usize,
    exhausted: bool,
}

impl ValueBudget {
    /// Spend one value. False once the budget is spent; the drain then
    /// classifies [`AuthoredValue::Other`] and stops walking.
    pub(crate) fn spend(&mut self) -> bool {
        if self.remaining == 0 {
            self.exhausted = true;
            return false;
        }
        self.remaining -= 1;
        true
    }

    /// Spend `count` values at once: the holes a list allocates without a
    /// value to classify. False, spending nothing more, when they do not fit.
    pub(crate) fn spend_many(&mut self, count: usize) -> bool {
        if count > self.remaining {
            self.remaining = 0;
            self.exhausted = true;
            return false;
        }
        self.remaining -= count;
        true
    }

    /// Whether a value was refused for want of budget.
    pub(crate) fn exhausted(&self) -> bool {
        self.exhausted
    }
}

/// Classify one manifest field under a fresh [`ValueBudget`]. A field that
/// spends it warns once, naming the field as `name`, and reads as absent, so
/// its resolver applies the field's defaults.
pub(crate) fn classify_bounded<E>(
    scope: &str,
    name: &str,
    classify: impl FnOnce(&mut ValueBudget) -> Result<AuthoredValue, E>,
) -> Result<AuthoredValue, E> {
    let mut budget = ValueBudget {
        remaining: MAX_AUTHORED_VALUES,
        exhausted: false,
    };
    let value = classify(&mut budget)?;
    if budget.exhausted() {
        log::warn!(
            "[Scripting] {scope}: `{name}` holds more than {MAX_AUTHORED_VALUES} values; ignoring it"
        );
        return Ok(AuthoredValue::Absent);
    }
    Ok(value)
}

/// One authored value as a VM drain classifies it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AuthoredValue {
    /// Missing, `null`, `undefined`, or `nil`.
    Absent,
    Bool(bool),
    Number(f64),
    String(String),
    /// Items in index order. A hole (a JS `undefined`, or a Luau integer key
    /// missing below the largest) is [`AuthoredValue::Absent`]; a Luau list
    /// counts from 1, so a hole at its start keeps its position.
    Array(Vec<AuthoredValue>),
    /// Keyed entries in the order the drain presents them: authored order
    /// from QuickJS, sorted by key from Luau.
    Object(Vec<(String, AuthoredValue)>),
    /// A Luau `{}`, which is both an empty array and an empty object.
    EmptyTable,
    /// Any other value: a function, a Luau table mixing string and integer
    /// keys or holding any other key, a non-UTF-8 string, a container past
    /// [`MAX_INPUT_CONTAINER_DEPTH`], a list past [`MAX_AUTHORED_LIST_LEN`],
    /// or a value past the field's [`ValueBudget`].
    Other,
}

impl AuthoredValue {
    /// Entries of an object-shaped value, or `None` when it is not one.
    pub(crate) fn into_entries(self) -> Option<Vec<(String, AuthoredValue)>> {
        match self {
            Self::Object(entries) => Some(entries),
            Self::EmptyTable => Some(Vec::new()),
            _ => None,
        }
    }

    /// Items of an array-shaped value, or `None` when it is not one.
    pub(crate) fn into_items(self) -> Option<Vec<AuthoredValue>> {
        match self {
            Self::Array(items) => Some(items),
            Self::EmptyTable => Some(Vec::new()),
            _ => None,
        }
    }
}

/// An object's keyed entries, as [`AuthoredValue::into_entries`] yields them.
type Fields = Vec<(String, AuthoredValue)>;

/// Remove and return `key`'s value from `entries`, or `Absent`.
fn take(entries: &mut Vec<(String, AuthoredValue)>, key: &str) -> AuthoredValue {
    match entries.iter().position(|(name, _)| name == key) {
        Some(index) => entries.swap_remove(index).1,
        None => AuthoredValue::Absent,
    }
}

/// Resolve the authored `input` value. `Absent` yields `None` (no block, the
/// engine table applies). Every malformed part reports once and degrades: a
/// list entry is named by its position, a field by its entry, and a replaced
/// copy's problems log at info. This never rejects the manifest.
pub(crate) fn resolve_authored_input_block(
    scope: &str,
    raw: AuthoredValue,
) -> Option<ModInputBlock> {
    if matches!(raw, AuthoredValue::Absent) {
        return None;
    }
    let Some(mut block) = raw.into_entries() else {
        log::warn!("[Scripting] {scope}: `input` must be an object; ignoring the input block");
        return None;
    };
    Some(ModInputBlock {
        commands: resolve_commands(scope, take(&mut block, "commands")),
        glyphs: resolve_glyphs(scope, take(&mut block, "glyphs")),
    })
}

/// One entry's place in `input.commands`, as findings name it: the 1-based
/// list position, the command it names, and the position of the later copy
/// that replaces it, if any.
struct EntrySite<'a> {
    position: usize,
    id: &'a str,
    replaced_by: Option<usize>,
}

impl std::fmt::Display for EntrySite<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (position, id) = (self.position, self.id);
        match self.replaced_by {
            None => write!(f, "`input.commands` entry {position} (`{id}`)"),
            Some(by) => write!(
                f,
                "`input.commands` entry {position} (`{id}`, replaced by entry {by})"
            ),
        }
    }
}

impl EntrySite<'_> {
    /// Log a problem with one of this entry's fields. A replaced copy's
    /// findings are its override's paper trail, not a defect in what applies:
    /// they log at info, without the consequence, which the copy never has.
    fn report(&self, scope: &str, problem: std::fmt::Arguments<'_>, consequence: &str) {
        if self.replaced_by.is_some() {
            log::info!("[Scripting] {scope}: {problem} in {self}");
        } else {
            log::warn!("[Scripting] {scope}: {problem} in {self}; {consequence}");
        }
    }
}

/// Warn once for a run of holes ending before `end` (1-based, exclusive).
fn warn_hole_run(scope: &str, start: usize, end: usize) {
    if end == start + 1 {
        log::warn!("[Scripting] {scope}: `input.commands` entry {start} is empty; skipping it");
    } else {
        let last = end - 1;
        log::warn!(
            "[Scripting] {scope}: `input.commands` entries {start}-{last} are empty; skipping them"
        );
    }
}

fn resolve_commands(scope: &str, raw: AuthoredValue) -> Vec<ModInputCommand> {
    if matches!(raw, AuthoredValue::Absent) {
        return Vec::new();
    }
    let Some(items) = raw.into_items() else {
        log::warn!(
            "[Scripting] {scope}: `input.commands` must be a list of at most \
             {MAX_AUTHORED_LIST_LEN} command entries (in Luau, keyed only by whole \
             numbers from 1); no author commands apply"
        );
        return Vec::new();
    };
    // Entries in list order, each with its 1-based position. Holes and
    // malformed entries warn here, in position order, and are skipped.
    let len = items.len();
    let mut entries: Vec<(usize, String, Fields)> = Vec::with_capacity(len);
    let mut hole_run_start: Option<usize> = None;
    for (index, item) in items.into_iter().enumerate() {
        let position = index + 1;
        if matches!(item, AuthoredValue::Absent) {
            hole_run_start.get_or_insert(position);
            continue;
        }
        if let Some(start) = hole_run_start.take() {
            warn_hole_run(scope, start, position);
        }
        let Some(mut fields) = item.into_entries() else {
            log::warn!(
                "[Scripting] {scope}: `input.commands` entry {position} must be an object \
                 such as `configureCommand` returns; skipping it"
            );
            continue;
        };
        let AuthoredValue::String(id) = take(&mut fields, "command") else {
            log::warn!(
                "[Scripting] {scope}: `input.commands` entry {position} must name its command \
                 in a `command` string; skipping it"
            );
            continue;
        };
        entries.push((position, id, fields));
    }
    if let Some(start) = hole_run_start {
        warn_hole_run(scope, start, len + 1);
    }

    // The copy of each command that applies: its last entry.
    let mut last_copy: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (position, id, _) in &entries {
        last_copy.insert(id.as_str(), *position);
    }
    let replaced_by: Vec<Option<usize>> = entries
        .iter()
        .map(|(position, id, _)| {
            let last = last_copy[id.as_str()];
            (last != *position).then_some(last)
        })
        .collect();

    entries
        .into_iter()
        .zip(replaced_by)
        .map(|((position, id, fields), replaced_by)| {
            resolve_entry(scope, position, id, replaced_by, fields)
        })
        .collect()
}

fn resolve_entry(
    scope: &str,
    position: usize,
    id: String,
    replaced_by: Option<usize>,
    mut fields: Vec<(String, AuthoredValue)>,
) -> ModInputCommand {
    let site = EntrySite {
        position,
        id: &id,
        replaced_by,
    };
    let string = |fields: &mut Vec<(String, AuthoredValue)>, key: &str| match take(fields, key) {
        AuthoredValue::Absent => None,
        AuthoredValue::String(value) => Some(value),
        _ => {
            site.report(
                scope,
                format_args!("`{key}` must be a string"),
                "ignoring it",
            );
            None
        }
    };
    let label = string(&mut fields, "label");
    let category = string(&mut fields, "category");
    let order = match take(&mut fields, "order") {
        AuthoredValue::Absent => None,
        AuthoredValue::Number(order) => Some(order),
        _ => {
            site.report(
                scope,
                format_args!("`order` must be a number"),
                "ignoring it",
            );
            None
        }
    };
    let show = match take(&mut fields, "show") {
        AuthoredValue::Absent => None,
        AuthoredValue::Bool(show) => Some(show),
        _ => {
            site.report(
                scope,
                format_args!("`show` must be a boolean"),
                "ignoring it",
            );
            None
        }
    };
    let keyboard_mouse = device_bindings(
        scope,
        &site,
        "keyboardMouse",
        take(&mut fields, "keyboardMouse"),
    );
    let gamepad = device_bindings(scope, &site, "gamepad", take(&mut fields, "gamepad"));
    ModInputCommand {
        position,
        label,
        category,
        order,
        show,
        keyboard_mouse,
        gamepad,
        id,
    }
}

/// A device class's binding list. Absent keeps the engine default (`None`);
/// a non-array, or a list past [`MAX_AUTHORED_LIST_LEN`], reports and is
/// treated as absent.
fn device_bindings(
    scope: &str,
    site: &EntrySite<'_>,
    key: &str,
    raw: AuthoredValue,
) -> Option<Vec<ModInputBinding>> {
    if matches!(raw, AuthoredValue::Absent) {
        return None;
    }
    let Some(items) = raw.into_items() else {
        site.report(
            scope,
            format_args!("`{key}` must be an array of at most {MAX_AUTHORED_LIST_LEN} bindings"),
            "the engine default applies",
        );
        return None;
    };
    Some(items.into_iter().map(binding).collect())
}

/// One binding entry. Malformed parts are kept in a form the engine diagnoses
/// (empty input, empty activator, NaN threshold) rather than warned here, so
/// each malformed binding yields exactly one diagnostic, from the engine. An
/// empty input stands for a binding that is not an object or has no `input`
/// string, and the engine names it so.
fn binding(raw: AuthoredValue) -> ModInputBinding {
    let Some(mut fields) = raw.into_entries() else {
        return ModInputBinding::default();
    };
    ModInputBinding {
        input: match take(&mut fields, "input") {
            AuthoredValue::String(input) => input,
            _ => String::new(),
        },
        activator: match take(&mut fields, "activator") {
            AuthoredValue::Absent => None,
            AuthoredValue::String(activator) => Some(activator),
            _ => Some(String::new()),
        },
        threshold: match take(&mut fields, "threshold") {
            AuthoredValue::Absent => None,
            AuthoredValue::Number(threshold) => Some(threshold),
            _ => Some(f64::NAN),
        },
    }
}

fn resolve_glyphs(scope: &str, raw: AuthoredValue) -> ModInputGlyphs {
    if matches!(raw, AuthoredValue::Absent) {
        return ModInputGlyphs::default();
    }
    let Some(mut families) = raw.into_entries() else {
        log::warn!("[Scripting] {scope}: `input.glyphs` must be an object; no glyph art applies");
        return ModInputGlyphs::default();
    };
    let mut family = |key: &str| match take(&mut families, key) {
        AuthoredValue::Absent => None,
        AuthoredValue::String(value) => Some(value),
        _ => {
            log::warn!("[Scripting] {scope}: `input.glyphs.{key}` must be a string; ignoring it");
            None
        }
    };
    ModInputGlyphs {
        keyboard_mouse: family("keyboardMouse"),
        xbox: family("xbox"),
        playstation: family("playstation"),
        nintendo: family("nintendo"),
    }
}
