//! `render`'s drawing: an orthographic, unlit view of a map as a display
//! list of polygons and text in pixel space, written as SVG or rasterized
//! to PNG. Both read the one list, so they show the same drawing.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod colour;
mod font;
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

/// What a shape draws: the object whose descriptor names it, and how.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mark {
    /// A world brush, or the entity whose brush or origin this is.
    pub(crate) object: ObjectId,
    pub(crate) drawn: Drawn,
    /// Index into [`Drawing::shapes`].
    pub(crate) shape: usize,
}

/// The display list both writers read, in paint order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Drawing {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) shapes: Vec<Shape>,
    pub(crate) marks: Vec<Mark>,
}

impl Drawing {
    /// How many marks were drawn each way: filled, outlined, glyphs (notes
    /// included).
    pub(crate) fn counts(&self) -> (usize, usize, usize) {
        let count = |test: fn(&Drawn) -> bool| self.marks.iter().filter(|m| test(&m.drawn)).count();
        (
            count(|drawn| matches!(drawn, Drawn::Filled(_))),
            count(|drawn| matches!(drawn, Drawn::Outlined(_))),
            count(|drawn| matches!(drawn, Drawn::Glyph | Drawn::Note)),
        )
    }
}
