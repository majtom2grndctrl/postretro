//! `render`'s drawing: an orthographic, unlit view of a map as a display
//! list of polygons and text in pixel space, written as SVG or rasterized
//! to PNG. Both read the one list, so they show the same drawing.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod colour;
mod font;
mod marks;
#[cfg(test)]
mod marks_tests;
pub(crate) mod png;
pub(crate) mod project;
mod raster;
mod scene;
pub(crate) mod svg;
#[cfg(test)]
mod tests;
mod window;

use crate::map::view::ObjectId;
use colour::Rgb;
pub(crate) use marks::{CEILING, classes as marks_by_class};
pub(crate) use scene::draw;
pub(crate) use window::Window;

/// One thing painted, in pixel space.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Shape {
    Polygon {
        points: Vec<[f64; 2]>,
        fill: Option<Rgb>,
        stroke: Rgb,
    },
    /// Its top-left corner at `at`.
    Text {
        at: [f64; 2],
        text: String,
        colour: Rgb,
    },
}

/// How an object was drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Drawn {
    /// Cut, and filled with this colour.
    Filled(Rgb),
    /// Drawn as an outline in this colour: beyond the cut, in elevation,
    /// of a class the game config draws see-through, or a `map_region`.
    Outlined(Rgb),
    /// A point entity's class glyph.
    Glyph,
    /// A `map_note`'s glyph.
    Note,
}

impl Drawn {
    /// The word the legend prints.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Filled(_) => "filled",
            Self::Outlined(_) => "outlined",
            Self::Glyph => "glyph",
            Self::Note => "note",
        }
    }
}

/// What a shape draws: the object it belongs to, and how.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Record {
    /// A world brush, or the entity whose brush or origin this is.
    pub(crate) object: ObjectId,
    pub(crate) drawn: Drawn,
    /// Index into [`Drawing::shapes`].
    pub(crate) shape: usize,
}

/// A box in image pixels from the top-left corner: left, top, right,
/// bottom.
pub(crate) type PixelBox = [f64; 4];

/// An object the view drew: one whose shape shows at least one pixel of
/// the image.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shown {
    /// A world brush or an entity; a brush entity once, for all its brushes.
    pub(crate) object: ObjectId,
    /// A brush entity filled when any of its brushes filled.
    pub(crate) drawn: Drawn,
    /// The part of its shape the image shows.
    pub(crate) pixels: PixelBox,
    /// Where its label goes: a glyph's centre, or the centre of the part of
    /// a brush's outline the image shows; a brush entity's first drawn
    /// brush's.
    pub(crate) anchor: [f64; 2],
    /// Its number on the image, from 1.
    pub(crate) mark: Option<usize>,
}

/// What a selection marked: present when a render asked for marks.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Marking {
    /// The marked objects in number order: entry 0 is mark 1.
    pub(crate) marked: Vec<ObjectId>,
    /// Selected objects that drew no mark, in `find`'s order.
    pub(crate) unmarked: Vec<ObjectId>,
}

/// The display list both writers read, in paint order, and the legend.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Drawing {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) shapes: Vec<Shape>,
    pub(crate) records: Vec<Record>,
    /// Every object drawn, in `find`'s order.
    pub(crate) objects: Vec<Shown>,
    pub(crate) marking: Option<Marking>,
    /// Each class drawn as a glyph, with its colour, sorted by class.
    pub(crate) colours: Vec<(String, Rgb)>,
}

impl Drawing {
    /// How many shapes were drawn each way: filled, outlined, glyphs (notes
    /// included).
    pub(crate) fn counts(&self) -> (usize, usize, usize) {
        let count =
            |test: fn(&Drawn) -> bool| self.records.iter().filter(|m| test(&m.drawn)).count();
        (
            count(|drawn| matches!(drawn, Drawn::Filled(_))),
            count(|drawn| matches!(drawn, Drawn::Outlined(_))),
            count(|drawn| matches!(drawn, Drawn::Glyph | Drawn::Note)),
        )
    }
}
