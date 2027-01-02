//! `render`: one view of one map, written as SVG or PNG to the `-o` path
//! and nowhere else. The selection picks the window and, with `--marks`,
//! the objects numbered on the image; everything the view draws inside the
//! window is drawn, and the output's legend names it.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fmt::Write;
use std::path::Path;

use glam::DVec3;

use super::args::Args;
use super::found::{find_all, read_words, suggestions_json, suggestions_text};
use super::input::{Input, loaded, path_and_terms};
use super::json::{Fields, Json};
use super::printed;
use super::refusal::{Refusal, usage};
use crate::map::draw::project::{Mode, Projection};
use crate::map::draw::{self, CEILING, Drawing, Window};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::output::{Failure, Output};
use crate::map::select::term::{self, Word};
use crate::map::view::ObjectId;

const VIEWS: &str = "--plan <z>, --section x=<n> or y=<n>, or --elevation +x|-x|+y|-y=<n>";

enum Format {
    Svg,
    Png,
}

pub(super) fn render(args: &Args) -> Result<Output, Refusal> {
    let (path, typed) = path_and_terms(args, "render", false)?;
    let marks = args.switch("--marks");
    if marks && typed.is_empty() {
        return Err(usage(
            "render --marks needs a selection: it numbers the selected objects",
        ));
    }
    let projection = projection(args)?;
    let (target, format) = target(args)?;
    let input = loaded(&path, false)?;
    let index = Index::build(&input.maps[0].document);
    let file = input.maps[0].file.clone();
    let words = read_words(&input, std::slice::from_ref(&index), &typed)?;
    let terms = term::terms(&index, &words);
    let (objects, idle) = if words.is_empty() {
        (None, Vec::new())
    } else {
        let (objects, idle) = selected(&input, &index, &words, &typed)?;
        (Some(objects), idle)
    };
    let selection = objects
        .as_deref()
        .map(|objects| (objects, terms.as_slice()));
    let window = Window::of(&index, &projection, selection);
    let drawing = draw::draw(
        &index,
        &projection,
        &window,
        objects.as_deref().filter(|_| marks),
    );
    if let Some(marking) = &drawing.marking
        && marking.marked.len() > CEILING
    {
        return Err(over_ceiling(&input, &index, &typed, &marking.marked));
    }
    let cannot = |message: String| Refusal::failure(Some(file.clone()), Failure::Input(message));
    let bytes = match format {
        Format::Svg => draw::svg::write(&drawing).into_bytes(),
        Format::Png => draw::png::encode(&drawing).map_err(cannot)?,
    };
    std::fs::write(&target, bytes)
        .map_err(|error| cannot(format!("cannot write {target}: {error}")))?;

    let (filled, outlined, glyphs) = drawing.counts();
    let header = Fields::new()
        .with("file", file.as_str())
        .with("output", target.as_str())
        .with("view", view_name(projection.mode))
        .with("at", Json::measure(projection.at))
        .with("looks", axis_name(projection.look))
        .with("right", axis_name(projection.right))
        .with("up", axis_name(projection.up))
        .with("window", window_json(&projection, &window))
        .with(
            "size",
            vec![drawing.width as usize, drawing.height as usize],
        )
        .with("filled", filled)
        .with("outlined", outlined)
        .with("glyphs", glyphs);
    let warnings = crate::map::query::warnings_json(&index);
    if args.json {
        let mut out = header.with("objects", objects_json(&index, &drawing));
        if let Some(marking) = &drawing.marking {
            let unmarked: Vec<Json> = marking
                .unmarked
                .iter()
                .map(|&object| Json::descriptor(index.descriptor(object)))
                .collect();
            out.push("unmarked", Json::Array(unmarked));
        }
        let out = out
            .with("colours", colours_json(&drawing))
            .with("suggestions", suggestions_json(&idle))
            .with("warnings", warnings)
            .build();
        return Ok(printed(0, out.to_json(), String::new()));
    }
    let mut text = header.with("warnings", warnings).build().to_text();
    legend_text(&index, &drawing, &mut text);
    let mut stderr = suggestions_text(&idle);
    for warning in &index.view.warnings {
        let _ = writeln!(stderr, "postretro map: {file}: {warning}");
    }
    Ok(printed(0, text, stderr))
}

/// A selection that would draw more than [`CEILING`] marks: exit 1, no
/// image, and the marks it would draw counted by class.
fn over_ceiling(
    input: &Input,
    index: &Index<'_>,
    typed: &[String],
    marked: &[ObjectId],
) -> Refusal {
    let counts = draw::marks_by_class(index, marked);
    let listed: Vec<String> = counts
        .iter()
        .map(|(class, count)| format!("{class} {count}"))
        .collect();
    let message = format!(
        "`{}` would draw {} marks, over the ceiling of {CEILING}: {}; narrow the selection \
         with class:, bounds: or a smaller in:",
        typed.join(" "),
        marked.len(),
        listed.join(", ")
    );
    Refusal::failure(Some(input.typed.clone()), Failure::Refused(message)).with_counts(counts)
}

/// Every drawn object in `find`'s order: descriptor, how it drew, its pixel
/// box, and its mark when numbered.
fn objects_json(index: &Index<'_>, drawing: &Drawing) -> Json {
    Json::Array(
        drawing
            .objects
            .iter()
            .map(|shown| {
                let mut fields = Fields::new()
                    .with(
                        "descriptor",
                        Json::descriptor(index.descriptor(shown.object)),
                    )
                    .with("drawn", shown.drawn.name())
                    .with(
                        "box",
                        Json::Array(shown.pixels.iter().map(|&at| Json::measure(at)).collect()),
                    );
                if let Some(mark) = shown.mark {
                    fields.push("mark", mark);
                }
                fields.build()
            })
            .collect(),
    )
}

fn colours_json(drawing: &Drawing) -> Json {
    Json::Array(
        drawing
            .colours
            .iter()
            .map(|(class, colour)| {
                Fields::new()
                    .with("class", class.as_str())
                    .with("colour", colour.hex())
                    .build()
            })
            .collect(),
    )
}

/// The legend for people: marks by number, the selection that drew no
/// mark, then the colour key. The full object list is `--json`'s.
fn legend_text(index: &Index<'_>, drawing: &Drawing, out: &mut String) {
    let section = |out: &mut String, title: &str, lines: Vec<String>| {
        if lines.is_empty() {
            let _ = writeln!(out, "{title}: none");
            return;
        }
        let _ = writeln!(out, "{title}:");
        for line in lines {
            let _ = writeln!(out, "  {line}");
        }
    };
    if let Some(marking) = &drawing.marking {
        let marks = marking
            .marked
            .iter()
            .enumerate()
            .map(|(number, &object)| format!("{} {}", number + 1, index.shell_descriptor(object)))
            .collect();
        section(out, "marks", marks);
        let unmarked = marking
            .unmarked
            .iter()
            .map(|&object| index.shell_descriptor(object).into_owned())
            .collect();
        section(out, "unmarked", unmarked);
    }
    let colours = drawing
        .colours
        .iter()
        .map(|(class, colour)| format!("{} {}", colour.hex(), shell_word(class)))
        .collect();
    section(out, "colours", colours);
}

/// The objects a selection names; none refuses with exit 1.
fn selected(
    input: &Input,
    index: &Index<'_>,
    words: &[Word],
    typed: &[String],
) -> Result<(Vec<ObjectId>, Vec<String>), Refusal> {
    let found = find_all(input, std::slice::from_ref(index), words)?;
    if found.objects.is_empty() {
        return Err(Refusal::failure(
            Some(input.typed.clone()),
            Failure::Refused(found.nothing_matches(typed)),
        ));
    }
    let objects = found.objects.iter().map(|&(_, object)| object);
    Ok((objects.collect(), found.idle))
}

/// The one view the arguments ask for.
fn projection(args: &Args) -> Result<Projection, Refusal> {
    let views: Vec<&(&str, String)> = args
        .valued
        .iter()
        .filter(|(name, _)| matches!(*name, "--plan" | "--section" | "--elevation"))
        .collect();
    let [(name, value)] = views.as_slice() else {
        return Err(usage(format!("render needs exactly one of {VIEWS}")));
    };
    let bad = || usage(format!("render: `{name} {value}` is not one of {VIEWS}"));
    let number = |text: &str| {
        text.parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(bad)
    };
    if *name == "--plan" {
        return Ok(Projection::plan(number(value)?));
    }
    let (axis, at) = value.split_once('=').ok_or_else(bad)?;
    let at = number(at)?;
    match (*name, axis) {
        ("--section", "x") => Ok(Projection::section(0, at)),
        ("--section", "y") => Ok(Projection::section(1, at)),
        ("--elevation", "+x") => Ok(Projection::elevation(0, 1.0, at)),
        ("--elevation", "-x") => Ok(Projection::elevation(0, -1.0, at)),
        ("--elevation", "+y") => Ok(Projection::elevation(1, 1.0, at)),
        ("--elevation", "-y") => Ok(Projection::elevation(1, -1.0, at)),
        _ => Err(bad()),
    }
}

/// The `-o` path and the format its extension names.
fn target(args: &Args) -> Result<(String, Format), Refusal> {
    let outputs: Vec<&str> = args
        .valued
        .iter()
        .filter(|(name, _)| *name == "-o")
        .map(|(_, value)| value.as_str())
        .collect();
    let [target] = outputs.as_slice() else {
        return Err(usage("render needs one `-o <image.svg or image.png>`"));
    };
    let extension = Path::new(target)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    let format = match extension.as_deref() {
        Some("svg") => Format::Svg,
        Some("png") => Format::Png,
        _ => {
            return Err(usage(format!("render writes .svg or .png, not `{target}`")));
        }
    };
    Ok((target.to_string(), format))
}

fn view_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Plan => "plan",
        Mode::Section => "section",
        Mode::Elevation => "elevation",
    }
}

/// `+x`, `-y`, … for a unit axis.
fn axis_name(direction: DVec3) -> &'static str {
    const NAMES: [(&str, &str); 3] = [("+x", "-x"), ("+y", "-y"), ("+z", "-z")];
    let axis = direction.abs().max_position();
    if direction[axis] > 0.0 {
        NAMES[axis].0
    } else {
        NAMES[axis].1
    }
}

/// The window as ranges of the map axes along the image's right and up.
fn window_json(projection: &Projection, window: &Window) -> Json {
    let range = |direction: DVec3, low: f64, high: f64| {
        let axis = direction.abs().max_position();
        let (low, high) = if direction[axis] > 0.0 {
            (low, high)
        } else {
            (-high, -low)
        };
        (
            ["x", "y", "z"][axis],
            Json::Array(vec![Json::measure(low), Json::measure(high)]),
        )
    };
    let (right, across) = range(projection.right, window.min.x, window.max.x);
    let (up, down) = range(projection.up, window.min.y, window.max.y);
    Fields::new().with(right, across).with(up, down).build()
}
