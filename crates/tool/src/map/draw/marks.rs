//! Marks: a short number on each selected object a render draws, so an
//! agent names what it sees by number and reads its descriptor from the
//! legend. Numbers follow `find`'s order; marks whose anchors share a
//! whole pixel share one label.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::collections::{BTreeMap, HashMap};

use super::colour;
use super::font;
use super::{Drawn, Marking, Shape, Shown, Window};
use crate::map::index::Index;
use crate::map::meta::REGION_CLASS;
use crate::map::view::{ObjectId, Owner};

/// The most marks one render draws. Past it a selection is refused: pages
/// of marks would have an agent match numbers across copies of a picture.
pub(crate) const CEILING: usize = 64;

/// Pixels between a label's text and its box's edge.
const PAD: f64 = 2.0;
/// Pixels between the lines of a label too wide for one.
const LINE_GAP: f64 = 2.0;
/// Pixels between a glyph's edge and the label beside it.
const GLYPH_GAP: f64 = 6.0;

/// Number the selected objects `objects` holds, in the selection's order,
/// and list the rest of the selection as unmarked.
///
/// A brush entity takes one mark when the selection holds it or any of its
/// brushes, numbered where the first of them falls; its brushes are not
/// listed apart. Regions, faces, groups, layers and `worldspawn` take none.
pub(crate) fn mark(index: &Index<'_>, selection: &[ObjectId], objects: &mut [Shown]) -> Marking {
    let at: HashMap<ObjectId, usize> = objects
        .iter()
        .enumerate()
        .map(|(place, shown)| (shown.object, place))
        .collect();
    let mut marking = Marking::default();
    for &object in selection {
        let target = markable(index, object).and_then(|target| at.get(&target).copied());
        let Some(place) = target else {
            marking.unmarked.push(object);
            continue;
        };
        if objects[place].mark.is_none() {
            marking.marked.push(objects[place].object);
            objects[place].mark = Some(marking.marked.len());
        }
    }
    marking
}

/// What a selected object's mark sits on: itself, or for a brush entity's
/// brush its entity. `None` for an object that never takes a mark.
fn markable(index: &Index<'_>, object: ObjectId) -> Option<ObjectId> {
    let is_region = |entity: usize| index.view.entity(entity).classname() == REGION_CLASS;
    match object {
        ObjectId::Entity(entity) if is_region(entity) => None,
        ObjectId::Entity(_) => Some(object),
        ObjectId::Brush(brush) => match index.view.brushes[brush].owner {
            Owner::World => Some(object),
            Owner::Entity(entity) if is_region(entity) => None,
            Owner::Entity(entity) => Some(ObjectId::Entity(entity)),
        },
        ObjectId::Worldspawn
        | ObjectId::Group(_)
        | ObjectId::Layer(_)
        | ObjectId::Face(_)
        | ObjectId::Region(_) => None,
    }
}

/// How many marked objects each class holds, world brushes as `brush`,
/// most first, then by class.
pub(crate) fn classes(index: &Index<'_>, marked: &[ObjectId]) -> Vec<(String, usize)> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for &object in marked {
        let class = match object {
            ObjectId::Entity(entity) => index.view.entity(entity).classname(),
            _ => "brush",
        };
        *counts.entry(class.to_string()).or_default() += 1;
    }
    let mut counts: Vec<(String, usize)> = counts.into_iter().collect();
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts
}

/// The labels' shapes: per label, a backing box then its numbers. Marks
/// whose anchors fall on one whole pixel share a label, numbers joined by
/// `/` in number order; labels are otherwise not moved apart.
pub(crate) fn labels(objects: &[Shown], window: &Window) -> Vec<Shape> {
    // Keyed by the lowest number, so labels paint in number order.
    let mut shared: BTreeMap<usize, (&Shown, Vec<usize>)> = BTreeMap::new();
    let mut by_pixel: HashMap<(i64, i64), usize> = HashMap::new();
    let mut marked: Vec<&Shown> = objects
        .iter()
        .filter(|shown| shown.mark.is_some())
        .collect();
    marked.sort_by_key(|shown| shown.mark);
    for shown in marked {
        let number = shown.mark.unwrap_or_default();
        let pixel = (
            shown.anchor[0].floor() as i64,
            shown.anchor[1].floor() as i64,
        );
        let first = *by_pixel.entry(pixel).or_insert(number);
        shared
            .entry(first)
            .or_insert_with(|| (shown, Vec::new()))
            .1
            .push(number);
    }
    let mut shapes = Vec::new();
    for (first, numbers) in shared.into_values() {
        label(first, &lines(&numbers, window), window, &mut shapes);
    }
    shapes
}

/// A shared label's numbers joined by `/`, broken after a `/` into lines
/// that fit the image's width, so a tall stack still lies inside it. Its
/// height needs no bound: [`CEILING`] numbers wrap to three lines, and the
/// window's margin keeps an image's shorter side near 93 pixels or more.
fn lines(numbers: &[usize], window: &Window) -> Vec<String> {
    let room = f64::from(window.width) - 1.0 - 2.0 * PAD;
    let fits = |text: &str| ink(text) <= room;
    let mut lines = vec![String::new()];
    for (place, number) in numbers.iter().enumerate() {
        let mut piece = number.to_string();
        if place + 1 < numbers.len() {
            piece.push('/');
        }
        let line = lines.last_mut().expect("one line at least");
        if !line.is_empty() && !fits(&format!("{line}{piece}")) {
            lines.push(piece);
        } else {
            line.push_str(&piece);
        }
    }
    lines
}

/// Pixels a line of text inks across: the last glyph's trailing gap is
/// not ink.
fn ink(text: &str) -> f64 {
    font::width(text) - (font::ADVANCE - (font::COLUMNS * font::SCALE) as f64)
}

/// One label: right of a glyph, or left of it where that runs off the
/// image; centred on a brush's anchor. Its box stays inside the image.
fn label(first: &Shown, lines: &[String], window: &Window, shapes: &mut Vec<Shape>) {
    let (width, height) = (f64::from(window.width), f64::from(window.height));
    let widest = lines.iter().map(|line| ink(line)).fold(0.0, f64::max);
    let count = lines.len() as f64;
    let size = [
        widest + 2.0 * PAD,
        count * font::HEIGHT + (count - 1.0) * LINE_GAP + 2.0 * PAD,
    ];
    let [x, y] = first.anchor;
    let mut left = match first.drawn {
        Drawn::Glyph | Drawn::Note => {
            let right = x + GLYPH_GAP;
            if right + size[0] > width - 1.0 {
                x - GLYPH_GAP - size[0]
            } else {
                right
            }
        }
        Drawn::Filled(_) | Drawn::Outlined(_) => x - size[0] / 2.0,
    };
    let mut top = y - size[1] / 2.0;
    // Whole pixels, so the PNG's box and text land where the SVG's do; the
    // box's right and bottom edges paint the pixel they sit on.
    left = left.round().clamp(0.0, (width - 1.0 - size[0]).max(0.0));
    top = top.round().clamp(0.0, (height - 1.0 - size[1]).max(0.0));
    let (right, bottom) = (left + size[0], top + size[1]);
    shapes.push(Shape::Polygon {
        points: vec![[left, top], [right, top], [right, bottom], [left, bottom]],
        fill: Some(colour::BACKGROUND),
        stroke: colour::TEXT,
    });
    for (row, line) in lines.iter().enumerate() {
        shapes.push(Shape::Text {
            at: [
                left + PAD,
                top + PAD + row as f64 * (font::HEIGHT + LINE_GAP),
            ],
            text: line.clone(),
            colour: colour::TEXT,
        });
    }
}
