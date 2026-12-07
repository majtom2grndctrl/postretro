//! A drawing as SVG text, in the same pixel space and paint order as its
//! PNG. Coordinates print to a hundredth of a pixel, as the drawing holds
//! them.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fmt::Write;

use super::colour::BACKGROUND;
use super::font;
use super::{Drawing, Shape};

pub(crate) fn write(drawing: &Drawing) -> String {
    let (width, height) = (drawing.width, drawing.height);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\" shape-rendering=\"crispEdges\">"
    );
    let _ = writeln!(
        out,
        "<rect width=\"{width}\" height=\"{height}\" fill=\"{}\"/>",
        BACKGROUND.hex()
    );
    for shape in &drawing.shapes {
        match shape {
            Shape::Polygon {
                points,
                fill,
                stroke,
            } => {
                let points: Vec<String> = points
                    .iter()
                    .map(|[x, y]| format!("{},{}", number(*x), number(*y)))
                    .collect();
                let fill = fill.map_or("none".to_string(), |fill| fill.hex());
                let _ = writeln!(
                    out,
                    "<polygon points=\"{}\" fill=\"{fill}\" stroke=\"{}\" stroke-width=\"1\"/>",
                    points.join(" "),
                    stroke.hex()
                );
            }
            Shape::Text { at, text, colour } => {
                // The PNG's bitmap font fixes the box: `font::width` wide,
                // `font::HEIGHT` tall, drawn from `at` downward. A monospace
                // face advances ~0.6 em, so size the em from the advance, put
                // the baseline on the box bottom, and let `textLength` pin the
                // width whatever face the viewer picks.
                let em = font::ADVANCE / 0.6;
                let _ = writeln!(
                    out,
                    "<text x=\"{}\" y=\"{}\" fill=\"{}\" font-family=\"monospace\" \
                     font-size=\"{}\" textLength=\"{}\" \
                     lengthAdjust=\"spacingAndGlyphs\" xml:space=\"preserve\">{}</text>",
                    number(at[0]),
                    number(at[1] + font::HEIGHT),
                    colour.hex(),
                    number(em),
                    number(font::width(text)),
                    escape(text)
                );
            }
        }
    }
    out.push_str("</svg>\n");
    out
}

/// A coordinate to a hundredth, trailing zeros trimmed, `-0` as `0`.
fn number(value: f64) -> String {
    let text = format!("{:.2}", value + 0.0);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_string()
    } else {
        text.to_string()
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            control if (control as u32) < 0x20 => out.push(' '),
            other => out.push(other),
        }
    }
    out
}
