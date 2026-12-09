// The mod's `input` block → the validated author layer. Validation degrades
// per command and device class: a diagnosed entry falls back to the engine
// default there, and nothing else changes. A command listed again replaces its
// earlier entry in that entry's place; the replaced copies are traced at info.
// See: context/lib/input.md §2 · context/lib/player_options.md §6

use std::collections::HashMap;

use postretro_scripting_core::runtime::{ModInputBinding, ModInputBlock, ModInputCommand};

use super::author_checks::{Finding, ReplacedCopies, check_layer, trace_base_findings};
use super::binding_table::{AuthorBinding, AuthorLayer, CommandPresentation, GlyphDirs};
use super::commands::Command;
use super::input_names::{DeviceClass, parse_input};
use super::player_rows::input_fits;
use super::relevance::show_override_allowed;
use super::types::{Activator, ActivatorKind, DEFAULT_ACTIVATOR_THRESHOLD, PhysicalInput};

/// The shortest activator threshold an author may set, in seconds: a few
/// frames at 60 Hz, so a tap stays possible to release in time.
const MIN_ACTIVATOR_THRESHOLD: f64 = 0.05;
/// The longest activator threshold an author may set, in seconds, before
/// `hold_timing_scale` lengthens it further.
const MAX_ACTIVATOR_THRESHOLD: f64 = 5.0;

fn parse_activator(raw: Option<&str>) -> Result<ActivatorKind, String> {
    match raw {
        None => Ok(ActivatorKind::Press),
        Some("press") => Ok(ActivatorKind::Press),
        Some("release") => Ok(ActivatorKind::Release),
        Some("tap") => Ok(ActivatorKind::Tap),
        Some("hold") => Ok(ActivatorKind::Hold),
        Some(other) => Err(format!("activator `{other}` is unknown")),
    }
}

fn activator_name(kind: ActivatorKind) -> &'static str {
    match kind {
        ActivatorKind::Press => "press",
        ActivatorKind::Release => "release",
        ActivatorKind::Tap => "tap",
        ActivatorKind::Hold => "hold",
    }
}

/// A threshold clamped into range: the problem and what was done about it,
/// for the caller to log at the entry's level.
struct ClampNote {
    problem: String,
    consequence: String,
}

/// Validate one authored binding for `command` on `class`.
fn validate_binding(
    command: Command,
    class: DeviceClass,
    binding: &ModInputBinding,
) -> Result<(AuthorBinding, Option<ClampNote>), String> {
    // The drain leaves `input` empty for a binding that is not an object or
    // has no `input` string.
    if binding.input.is_empty() {
        return Err("a binding must be an object with an `input` string".to_string());
    }
    let input = parse_input(&binding.input)
        .ok_or_else(|| format!("`{}` is not a known input", binding.input))?;
    if !input_fits(command, class, input) {
        return Err(format!(
            "`{}` cannot drive `{}` on {}",
            binding.input,
            command.id(),
            class.manifest_key()
        ));
    }
    let kind = parse_activator(binding.activator.as_deref())?;
    if !command.accepts(kind) {
        return Err(format!(
            "`{}` does not accept the `{}` activator",
            command.id(),
            activator_name(kind)
        ));
    }
    if matches!(
        input,
        PhysicalInput::MouseWheelUp | PhysicalInput::MouseWheelDown
    ) && kind != ActivatorKind::Press
    {
        return Err(format!(
            "`{}` is a wheel notch and takes `press` only",
            binding.input
        ));
    }
    // Clamped while still f64, so a value f32 cannot hold (1e-50 would round
    // to 0, 1e300 to infinity) clamps like any other out-of-range value.
    let (threshold, note) = match binding.threshold {
        None => (DEFAULT_ACTIVATOR_THRESHOLD, None),
        Some(seconds) if seconds.is_finite() && seconds > 0.0 => {
            let clamped = seconds.clamp(MIN_ACTIVATOR_THRESHOLD, MAX_ACTIVATOR_THRESHOLD);
            let note = (clamped != seconds).then(|| ClampNote {
                problem: format!(
                    "`threshold` {seconds:?}s is outside \
                     {MIN_ACTIVATOR_THRESHOLD}s..={MAX_ACTIVATOR_THRESHOLD}s"
                ),
                consequence: format!("using {clamped}s"),
            });
            (clamped as f32, note)
        }
        Some(_) => return Err("`threshold` must be a positive number of seconds".to_string()),
    };
    Ok((
        AuthorBinding {
            input,
            activator: Activator::with_threshold(kind, threshold),
        },
        note,
    ))
}

/// Where one authored entry sits, for naming it in a finding: as itself, or
/// as a copy a later entry replaces.
#[derive(Clone, Copy)]
struct EntryName<'a> {
    id: &'a str,
    position: usize,
    /// Whether the command is listed more than once, so its name needs the
    /// entry's position to say which copy is meant.
    repeated: bool,
    replaced_by: Option<usize>,
}

impl std::fmt::Display for EntryName<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.replaced_by {
            None if self.repeated => write!(f, "`{}` (entry {})", self.id, self.position),
            None => write!(f, "`{}`", self.id),
            Some(by) => write!(
                f,
                "`{}` (entry {}, replaced by entry {by})",
                self.id, self.position
            ),
        }
    }
}

impl EntryName<'_> {
    /// Log one finding about this entry. The copy that applies warns, with
    /// the consequence. A replaced copy's finding is its override's paper
    /// trail: info, naming it replaced, with no consequence, since nothing it
    /// set applies.
    fn report(self, problem: std::fmt::Arguments<'_>, consequence: &str) {
        if self.replaced_by.is_some() {
            log::info!("[Input] input block: {self}{problem}");
        } else {
            log::warn!("[Input] input block: {self}{problem}; {consequence}");
        }
    }
}

/// One authored entry, validated once. Both the final layer and the
/// first-copies layer are built from these, so no finding logs twice.
struct ValidatedEntry {
    command: Command,
    show: Option<bool>,
    presentation: CommandPresentation,
    /// Per device class the entry sets: its bindings, or `None` where a
    /// binding was diagnosed and the class falls back.
    classes: Vec<(DeviceClass, Option<Vec<AuthorBinding>>)>,
}

fn validate_entry(
    authored: &ModInputCommand,
    command: Command,
    name: EntryName<'_>,
) -> ValidatedEntry {
    let show = match authored.show {
        Some(_) if !show_override_allowed(command) => {
            name.report(
                format_args!(" cannot be shown or hidden"),
                "ignoring `show`",
            );
            None
        }
        show => show,
    };
    let mut classes = Vec::new();
    for (class, list) in [
        (DeviceClass::KeyboardMouse, &authored.keyboard_mouse),
        (DeviceClass::Gamepad, &authored.gamepad),
    ] {
        let Some(list) = list else {
            continue;
        };
        let mut bindings = Some(Vec::with_capacity(list.len()));
        for binding in list {
            match validate_binding(command, class, binding) {
                Ok((binding, note)) => {
                    if let Some(note) = note {
                        name.report(
                            format_args!(" on {}: {}", class.manifest_key(), note.problem),
                            &note.consequence,
                        );
                    }
                    if let Some(bindings) = &mut bindings {
                        bindings.push(binding);
                    }
                }
                Err(reason) => {
                    name.report(
                        format_args!(" on {}: {reason}", class.manifest_key()),
                        "using the engine default there",
                    );
                    // One bad binding sends the whole class to the engine
                    // default, so the rest are moot and the class reports once.
                    bindings = None;
                    break;
                }
            }
        }
        classes.push((class, bindings));
    }
    ValidatedEntry {
        command,
        show,
        presentation: CommandPresentation {
            label: authored.label.clone(),
            category: authored.category.clone(),
            order: authored.order,
        },
        classes,
    }
}

/// Lay out validated entries as a layer, in the order given. Returns the
/// layer and the command and class pairs whose entries fell back.
fn layer_of<'a>(
    entries: impl Iterator<Item = &'a ValidatedEntry>,
) -> (AuthorLayer, Vec<(Command, DeviceClass)>) {
    let mut layer = AuthorLayer::default();
    let mut fell_back = Vec::new();
    for entry in entries {
        layer.manifest_order.push(entry.command);
        if let Some(show) = entry.show {
            layer.show.insert(entry.command, show);
        }
        layer
            .presentation
            .insert(entry.command, entry.presentation.clone());
        for (class, bindings) in &entry.classes {
            match bindings {
                Some(bindings) => {
                    layer
                        .defaults
                        .insert((entry.command, *class), bindings.clone());
                }
                None => fell_back.push((entry.command, *class)),
            }
        }
    }
    (layer, fell_back)
}

/// Build the author layer from the mod's `input` block. With no block the
/// layer is empty and the engine table applies.
///
/// A command listed more than once takes its last entry, in its first entry's
/// place in manifest order, as a key reassigned in a spread JS object keeps
/// its place. The replaced copies stay traceable: their own findings log at
/// info, and the cross-entry checks run once more on the layer the first
/// copies form, tracing at info each finding the final layer lacks.
pub fn author_layer_from_block(block: Option<&ModInputBlock>) -> AuthorLayer {
    let Some(block) = block else {
        return AuthorLayer::default();
    };

    // Each command's copies, by list index, grouped under its first, by ID
    // string as the drain groups them.
    let mut copies: Vec<Vec<usize>> = Vec::new();
    let mut group_of: HashMap<&str, usize> = HashMap::new();
    for (index, authored) in block.commands.iter().enumerate() {
        let id = authored.id.as_str();
        match group_of.get(id) {
            Some(&group) => copies[group].push(index),
            None => {
                group_of.insert(id, copies.len());
                copies.push(vec![index]);
            }
        }
    }

    // Validate every entry once, in list order. `validated[i]` is `None` for
    // an unknown command.
    let mut validated: Vec<Option<ValidatedEntry>> = Vec::with_capacity(block.commands.len());
    let mut replaced_by: Vec<Option<usize>> = vec![None; block.commands.len()];
    let mut repeated = vec![false; block.commands.len()];
    for indices in &copies {
        let last = *indices.last().expect("a group holds its first copy");
        for &index in &indices[..indices.len() - 1] {
            replaced_by[index] = Some(block.commands[last].position);
        }
        if indices.len() > 1 {
            repeated[last] = true;
        }
    }
    for (index, authored) in block.commands.iter().enumerate() {
        let name = EntryName {
            id: &authored.id,
            position: authored.position,
            repeated: repeated[index],
            replaced_by: replaced_by[index],
        };
        let Some(command) = Command::from_id(&authored.id) else {
            name.report(format_args!(" is an unknown command"), "ignoring it");
            validated.push(None);
            continue;
        };
        validated.push(Some(validate_entry(authored, command, name)));
    }

    // The override trail: one line per command listed more than once.
    let mut replaced = ReplacedCopies::new();
    for indices in &copies {
        let [first, .., last] = indices.as_slice() else {
            continue;
        };
        let Some(entry) = &validated[*last] else {
            continue;
        };
        let (first, last) = (&block.commands[*first], &block.commands[*last]);
        let positions: Vec<String> = indices
            .iter()
            .map(|&index| block.commands[index].position.to_string())
            .collect();
        log::info!(
            "[Input] input block: `{}` is listed {} times (entries {}); entry {} applies in \
             entry {}'s place",
            entry.command.id(),
            indices.len(),
            positions.join(", "),
            last.position,
            first.position
        );
        replaced.insert(entry.command, (first.position, last.position));
    }

    // The layer that applies: each command's last copy, at its first copy's
    // place.
    let (mut layer, mut fell_back) = layer_of(
        copies
            .iter()
            .filter_map(|indices| validated[*indices.last()?].as_ref()),
    );
    let applied = check_layer(&mut layer, &mut fell_back);
    for finding in &applied {
        finding.warn();
    }

    // The layer the first copies form, checked again so a defect an override
    // hides stays traceable. Nothing from it applies.
    if !replaced.is_empty() {
        let (mut base, mut base_fell_back) = layer_of(
            copies
                .iter()
                .filter_map(|indices| validated[indices[0]].as_ref()),
        );
        let base_findings: Vec<Finding> = check_layer(&mut base, &mut base_fell_back);
        trace_base_findings(&base_findings, &applied, &replaced);
    }

    layer.glyphs = GlyphDirs {
        keyboard_mouse: block.glyphs.keyboard_mouse.clone(),
        xbox: block.glyphs.xbox.clone(),
        playstation: block.glyphs.playstation.clone(),
        nintendo: block.glyphs.nintendo.clone(),
    };
    layer
}
