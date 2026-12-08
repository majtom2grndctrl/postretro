//! What a render draws of a map, as a display list: cut brushes filled,
//! outlines beyond the cut, see-through classes and regions outlined,
//! point entities as glyphs, and the text over them; and the legend of
//! what it drew. Paint order is by layer, then file order, so reruns build
//! the same list.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::DVec2;

use super::colour::{self, Rgb};
use super::marks;
use super::project::{Part, Projection};
use super::{Drawing, Drawn, PixelBox, Record, Shape, Shown, Window};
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
/// The gap between a region's outline corner and its name.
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

/// A shape, and the object it draws unless it is text or a label's box.
type Painted = (Shape, Option<(ObjectId, Drawn)>);

#[derive(Default)]
struct Builder {
    layers: [Vec<Painted>; 5],
    /// Regions whose name is already written.
    named: HashSet<ObjectId>,
    /// Every object drawn so far, unordered.
    shown: HashMap<ObjectId, Shown>,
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

    /// Note that `object` drew `pixels` of the image. A brush entity's
    /// first drawn brush sets its anchor; its box grows to hold them all.
    fn saw(&mut self, object: ObjectId, drawn: Drawn, pixels: PixelBox, anchor: [f64; 2]) {
        self.shown
            .entry(object)
            .and_modify(|shown| {
                if matches!(drawn, Drawn::Filled(_)) && !matches!(shown.drawn, Drawn::Filled(_)) {
                    shown.drawn = drawn;
                }
                shown.pixels = [
                    shown.pixels[0].min(pixels[0]),
                    shown.pixels[1].min(pixels[1]),
                    shown.pixels[2].max(pixels[2]),
                    shown.pixels[3].max(pixels[3]),
                ];
            })
            .or_insert(Shown {
                object,
                drawn,
                pixels,
                anchor,
                mark: None,
            });
    }

    fn finish(
        mut self,
        index: &Index<'_>,
        window: &Window,
        selection: Option<&[ObjectId]>,
    ) -> Drawing {
        let mut objects: Vec<Shown> = self.shown.into_values().collect();
        objects.sort_by_key(|shown| index.file_order(shown.object));
        let marking = selection.map(|selection| marks::mark(index, selection, &mut objects));
        for shape in marks::labels(&objects, window) {
            self.layers[TEXT].push((shape, None));
        }
        let mut colours = BTreeMap::new();
        for shown in &objects {
            let ObjectId::Entity(entity) = shown.object else {
                continue;
            };
            let classname = index.view.entity(entity).classname();
            match shown.drawn {
                Drawn::Glyph => colours.insert(classname.to_string(), colour::of_name(classname)),
                Drawn::Note => colours.insert(classname.to_string(), colour::NOTE),
                Drawn::Filled(_) | Drawn::Outlined(_) => None,
            };
        }
        let mut shapes = Vec::new();
        let mut records = Vec::new();
        for (shape, record) in self.layers.into_iter().flatten() {
            if let Some((object, drawn)) = record {
                records.push(Record {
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
            records,
            objects,
            marking,
            colours: colours.into_iter().collect(),
        }
    }
}

/// The display list for one view of the map through `window`, and the
/// legend of what it drew. With a `selection`, in `find`'s order, each
/// selected object it draws carries a number.
pub(crate) fn draw(
    index: &Index<'_>,
    projection: &Projection,
    window: &Window,
    selection: Option<&[ObjectId]>,
) -> Drawing {
    let mut builder = Builder::default();
    for brush in 0..index.view.brushes.len() {
        draw_brush(index, projection, window, brush, &mut builder);
    }
    for entity in 0..index.view.entities.len() {
        draw_point(index, projection, window, entity, &mut builder);
    }
    builder.finish(index, window, selection)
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
    // A brush whose box reaches the window can still show no pixel of the
    // image: it is not drawn. Only a fill paints its interior.
    let filled = cut && class == Class::Solid;
    let Some(pixels) = window.shown(&points, filled) else {
        return;
    };
    let outlined = |stroke: Rgb| Shape::Polygon {
        points: points.clone(),
        fill: None,
        stroke,
    };
    let drawn = match (cut, class) {
        (true, Class::Solid) => {
            let fill = colour::of_name(&colour::fill_texture(index, brush).unwrap_or_default());
            let shape = Shape::Polygon {
                points: points.clone(),
                fill: Some(fill),
                stroke: colour::FILL_EDGE,
            };
            let drawn = Drawn::Filled(fill);
            builder.push(FILLS, shape, (object, drawn));
            drawn
        }
        (_, Class::Region) => {
            let drawn = Drawn::Outlined(colour::REGION);
            builder.push(OUTLINES, outlined(colour::REGION), (object, drawn));
            let name = region_name(index, object);
            if let Some(name) = name.filter(|_| builder.named.insert(object)) {
                // Inside the outline's top-left corner, or the image's when
                // the region reaches past it.
                builder.text([pixels[0] + TEXT_GAP, pixels[1] + TEXT_GAP], name);
            }
            drawn
        }
        (true, Class::SeeThrough) => {
            let drawn = Drawn::Outlined(colour::SEE_THROUGH);
            builder.push(OUTLINES, outlined(colour::SEE_THROUGH), (object, drawn));
            drawn
        }
        (false, Class::SeeThrough) => {
            let drawn = Drawn::Outlined(colour::SEE_THROUGH);
            builder.push(BEYOND, outlined(colour::SEE_THROUGH), (object, drawn));
            drawn
        }
        (false, Class::Solid) => {
            let drawn = Drawn::Outlined(colour::BEYOND);
            builder.push(BEYOND, outlined(colour::BEYOND), (object, drawn));
            drawn
        }
    };
    // Centred on the part of the outline the image shows.
    let anchor = [(pixels[0] + pixels[2]) / 2.0, (pixels[1] + pixels[3]) / 2.0];
    builder.saw(object, drawn, pixels, anchor);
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
    let points: Vec<[f64; 2]> = glyph.iter().map(|[dx, dy]| [x + dx, y + dy]).collect();
    let Some(pixels) = window.shown(&points, true) else {
        return;
    };
    let shape = Shape::Polygon {
        points,
        fill: Some(fill),
        stroke: colour::GLYPH_EDGE,
    };
    let object = ObjectId::Entity(entity);
    builder.push(GLYPHS, shape, (object, drawn));
    builder.saw(object, drawn, pixels, [x, y]);
}

/// The box a map-space outline covers.
fn extent(outline: &[DVec2]) -> (DVec2, DVec2) {
    outline.iter().fold(
        (DVec2::INFINITY, DVec2::NEG_INFINITY),
        |(low, high), &point| (low.min(point), high.max(point)),
    )
}
