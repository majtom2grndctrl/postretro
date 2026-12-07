//! `render`: one view of one map, written as SVG or PNG to the `-o` path
//! and nowhere else. The selection picks the window; everything the view
//! draws inside it is drawn.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fmt::Write;
use std::path::Path;

use glam::DVec3;

use super::args::Args;
use super::json::{Fields, Json};
use super::{Input, Refusal, find_all, loaded, path_and_terms, printed, read_words, usage};
use crate::map::draw::project::{Mode, Projection};
use crate::map::draw::{self, Window};
use crate::map::index::Index;
use crate::map::output::{Failure, Output};
use crate::map::select::{self, Word};
use crate::map::view::ObjectId;

const VIEWS: &str = "--plan <z>, --section x=<n> or y=<n>, or --elevation +x|-x|+y|-y=<n>";

enum Format {
    Svg,
    Png,
}

pub(super) fn render(args: &Args) -> Result<Output, Refusal> {
    let (path, typed) = path_and_terms(args, "render", false)?;
    let projection = projection(args)?;
    let (target, format) = target(args)?;
    let input = loaded(&path, false)?;
    let index = Index::build(&input.maps[0].document);
    let file = input.maps[0].file.clone();
    let words = read_words(&input, std::slice::from_ref(&index), &typed)?;
    let terms = select::terms(&index, &words);
    let objects = if words.is_empty() {
        None
    } else {
        Some(selected(&input, &index, &words, &typed)?)
    };
    let selection = objects
        .as_deref()
        .map(|objects| (objects, terms.as_slice()));
    let window = Window::of(&index, &projection, selection);
    let drawing = draw::draw(&index, &projection, &window, args.switch("--descriptors"));
    let cannot = |message: String| Refusal::failure(Some(file.clone()), Failure::Input(message));
    let bytes = match format {
        Format::Svg => draw::svg::write(&drawing).into_bytes(),
        Format::Png => draw::png::encode(&drawing).map_err(cannot)?,
    };
    std::fs::write(&target, bytes)
        .map_err(|error| cannot(format!("cannot write {target}: {error}")))?;

    let (filled, outlined, glyphs) = drawing.counts();
    let out = Fields::new()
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
        .with("glyphs", glyphs)
        .with("warnings", crate::map::query::warnings_json(&index))
        .build();
    if args.json {
        return Ok(printed(0, out.to_json(), String::new()));
    }
    let mut stderr = String::new();
    for warning in &index.view.warnings {
        let _ = writeln!(stderr, "postretro map: {file}: {warning}");
    }
    Ok(printed(0, out.to_text(), stderr))
}

/// The objects a selection names; none refuses with exit 1.
fn selected(
    input: &Input,
    index: &Index<'_>,
    words: &[Word],
    typed: &[String],
) -> Result<Vec<ObjectId>, Refusal> {
    let found = find_all(input, std::slice::from_ref(index), words)?;
    if found.objects.is_empty() {
        let mut message = format!("nothing matches `{}`", typed.join(" "));
        for suggestion in &found.suggestions {
            let _ = write!(message, "; {suggestion}");
        }
        return Err(Refusal::failure(
            Some(input.typed.clone()),
            Failure::Refused(message),
        ));
    }
    Ok(found.objects.iter().map(|&(_, object)| object).collect())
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
