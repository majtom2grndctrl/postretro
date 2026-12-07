//! What a render draws of a map, as a display list: cut brushes filled,
//! outlines beyond the cut, see-through classes and regions outlined,
//! point entities as glyphs, and the text over them. Paint order is by
//! layer, then file order, so reruns build the same list.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::HashSet;

use glam::DVec2;

use super::colour::{self, Rgb};
use super::font;
use super::project::{Part, Projection};
use super::{Drawing, Drawn, Mark, Shape, Window};
use crate::map::game_config::GameConfig;
use crate::map::index::{Index, NAME_KEY};
use crate::map::meta::{NOTE_CLASS, REGION_CLASS};
use crate::map::view::{ObjectId, Owner};

/// Paint layers, bottom to top.
const BEYOND: usize = 0;
const FILLS: usize = 1;
const OUTLINES: usize = 2;
const GLYPHS: usize = 3;
const TEXT: usize = 4;

/// A point entity's glyph: an octagon about its origin, in pixels.
const CLASS_GLYPH: [[f64; 2]; 8] = [
    [-2.0, -5.0],
    [2.0, -5.0],
    [5.0, -2.0],
    [5.0, 2.0],
    [2.0, 5.0],
    [-2.0, 5.0],
    [-5.0, 2.0],
    [-5.0, -2.0],
];
/// A note's glyph: a page with a folded corner.
const NOTE_GLYPH: [[f64; 2]; 5] = [
    [-5.0, -5.0],
    [2.0, -5.0],
    [5.0, -2.0],
    [5.0, 5.0],
    [-5.0, 5.0],
];
/// Half a glyph's width, and the gap before its text.
const GLYPH_REACH: f64 = 5.0;
const TEXT_GAP: f64 = 3.0;

/// How a brush's class draws.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    Solid,
    /// Tagged `transparent` in the SDK's game config.
    SeeThrough,
    /// A `map_region`: outlined, with its name.
    Region,
}

/// A shape, and the object it draws unless it is text.
type Painted = (Shape, Option<(ObjectId, Drawn)>);

#[derive(Default)]
struct Builder {
    layers: [Vec<Painted>; 5],
    /// Objects whose descriptor, or region name, is already written.
    described: HashSet<ObjectId>,
    named: HashSet<ObjectId>,
}

impl Builder {
    fn push(&mut self, layer: usize, shape: Shape, mark: (ObjectId, Drawn)) {
        self.layers[layer].push((shape, Some(mark)));
    }

    fn text(&mut self, at: [f64; 2], text: &str) {
        self.layers[TEXT].push((
            Shape::Text {
                at,
                text: text.to_string(),
                colour: colour::TEXT,
            },
            None,
        ));
    }

    fn finish(self, window: &Window) -> Drawing {
        let mut shapes = Vec::new();
        let mut marks = Vec::new();
        for (shape, mark) in self.layers.into_iter().flatten() {
            if let Some((object, drawn)) = mark {
                marks.push(Mark {
                    object,
                    drawn,
                    shape: shapes.len(),
                });
            }
            shapes.push(shape);
        }
        Drawing {
            width: window.width,
            height: window.height,
            shapes,
            marks,
        }
    }
}

/// The display list for one view of the map through `window`. With
/// `descriptors`, each drawn object's descriptor is written on it.
pub(crate) fn draw(
    index: &Index<'_>,
    projection: &Projection,
    window: &Window,
    descriptors: bool,
) -> Drawing {
    let mut builder = Builder::default();
    for brush in 0..index.view.brushes.len() {
        draw_brush(index, projection, window, descriptors, brush, &mut builder);
    }
    for entity in 0..index.view.entities.len() {
        draw_point(index, projection, window, descriptors, entity, &mut builder);
    }
    builder.finish(window)
}

/// What names a brush in the image, and how its class draws.
fn class_of(index: &Index<'_>, brush: usize) -> (ObjectId, Class) {
    match index.view.brushes[brush].owner {
        Owner::World => (ObjectId::Brush(brush), Class::Solid),
        Owner::Entity(entity) => {
            let classname = index.view.entity(entity).classname();
            let class = if classname == REGION_CLASS {
                Class::Region
            } else if GameConfig::get().is_transparent(classname) {
                Class::SeeThrough
            } else {
                Class::Solid
            };
            (ObjectId::Entity(entity), class)
        }
    }
}

fn draw_brush(
    index: &Index<'_>,
    projection: &Projection,
    window: &Window,
    descriptors: bool,
    brush: usize,
    builder: &mut Builder,
) {
    // A brush whose planes bound no solid draws nothing.
    let Some(hull) = &index.view.brushes[brush].hull else {
        return;
    };
    let Some(part) = projection.part(hull) else {
        return;
    };
    let (outline, cut) = match part {
        Part::Cut(outline) => (outline, true),
        Part::Beyond(outline) => (outline, false),
    };
    let (low, high) = extent(&outline);
    if !window.meets(low, high) {
        return;
    }
    let points: Vec<[f64; 2]> = outline.iter().map(|&point| window.pixel(point)).collect();
    let (object, class) = class_of(index, brush);
    let outlined = |stroke: Rgb| Shape::Polygon {
        points: points.clone(),
        fill: None,
        stroke,
    };
    match (cut, class) {
        (true, Class::Solid) => {
            let fill = colour::of_name(&colour::fill_texture(index, brush).unwrap_or_default());
            let shape = Shape::Polygon {
                points: points.clone(),
                fill: Some(fill),
                stroke: colour::FILL_EDGE,
            };
            builder.push(FILLS, shape, (object, Drawn::Filled(fill)));
        }
        (_, Class::Region) => {
            let stroke = colour::REGION;
            builder.push(
                OUTLINES,
                outlined(stroke),
                (object, Drawn::Outlined(stroke)),
            );
            let name = region_name(index, object);
            if let Some(name) = name.filter(|_| builder.named.insert(object)) {
                // Inside the outline's top-left corner, or the image's when
                // the region reaches past it.
                let corner = pixel_extent(&points).0.map(|value| value.max(0.0));
                builder.text([corner[0] + TEXT_GAP, corner[1] + TEXT_GAP], name);
            }
        }
        (true, Class::SeeThrough) => {
            let stroke = colour::SEE_THROUGH;
            builder.push(
                OUTLINES,
                outlined(stroke),
                (object, Drawn::Outlined(stroke)),
            );
        }
        (false, Class::SeeThrough) => {
            let stroke = colour::SEE_THROUGH;
            builder.push(BEYOND, outlined(stroke), (object, Drawn::Outlined(stroke)));
        }
        (false, Class::Solid) => {
            let stroke = colour::BEYOND;
            builder.push(BEYOND, outlined(stroke), (object, Drawn::Outlined(stroke)));
        }
    }
    if descriptors && builder.described.insert(object) {
        let text = index.descriptor(object);
        let (low, high) = pixel_extent(&points);
        // Centred on the part of the outline the image shows, and kept
        // inside the image where it fits.
        let size = [f64::from(window.width), f64::from(window.height)];
        let extent = [font::width(text), font::HEIGHT];
        let at = [0, 1].map(|axis| {
            let (low, high) = (low[axis].max(0.0), high[axis].min(size[axis]));
            ((low + high - extent[axis]) / 2.0).clamp(0.0, (size[axis] - extent[axis]).max(0.0))
        });
        builder.text(at, text);
    }
}

fn region_name<'d>(index: &Index<'d>, object: ObjectId) -> Option<&'d str> {
    let ObjectId::Entity(entity) = object else {
        return None;
    };
    index
        .view
        .entity(entity)
        .property(NAME_KEY)
        .filter(|name| !name.is_empty())
}

fn draw_point(
    index: &Index<'_>,
    projection: &Projection,
    window: &Window,
    descriptors: bool,
    entity: usize,
    builder: &mut Builder,
) {
    let Some(origin) = index.view.entities[entity].origin else {
        return;
    };
    // Every point entity in the window draws, whatever its depth: a glyph
    // hides nothing, and an agent names lights from a plan cut below them.
    let at = projection.flatten(origin);
    if !window.meets(at, at) {
        return;
    }
    let [x, y] = window.pixel(at);
    let classname = index.view.entity(entity).classname();
    let (glyph, fill, drawn): (&[[f64; 2]], Rgb, Drawn) = if classname == NOTE_CLASS {
        (&NOTE_GLYPH, colour::NOTE, Drawn::Note)
    } else {
        (&CLASS_GLYPH, colour::of_name(classname), Drawn::Glyph)
    };
    let shape = Shape::Polygon {
        points: glyph.iter().map(|[dx, dy]| [x + dx, y + dy]).collect(),
        fill: Some(fill),
        stroke: colour::GLYPH_EDGE,
    };
    let object = ObjectId::Entity(entity);
    builder.push(GLYPHS, shape, (object, drawn));
    if descriptors && builder.described.insert(object) {
        let text = index.descriptor(object);
        let size = [f64::from(window.width), f64::from(window.height)];
        let extent = [font::width(text), font::HEIGHT];
        // Right of the glyph; left of it when that would run off the image.
        let mut at = [x + GLYPH_REACH + TEXT_GAP, y - font::HEIGHT / 2.0];
        if at[0] + extent[0] > size[0] {
            at[0] = x - GLYPH_REACH - TEXT_GAP - extent[0];
        }
        let at = [0, 1].map(|axis| at[axis].clamp(0.0, (size[axis] - extent[axis]).max(0.0)));
        builder.text(at, text);
    }
}

/// The box a map-space outline covers.
fn extent(outline: &[DVec2]) -> (DVec2, DVec2) {
    outline.iter().fold(
        (DVec2::INFINITY, DVec2::NEG_INFINITY),
        |(low, high), &point| (low.min(point), high.max(point)),
    )
}

/// The box pixel points cover, top-left then bottom-right.
fn pixel_extent(points: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    points.iter().fold(
        ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
        |(low, high), point| {
            (
                [low[0].min(point[0]), low[1].min(point[1])],
                [high[0].max(point[0]), high[1].max(point[1])],
            )
        },
    )
}
