//! Counting the objects of a map that equal a recorded one, by content.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use super::ObjectText;
use crate::map::document::{Brush, Document, Face, SurfaceField};
use crate::map::view::containers::{ContainerKind, ID_KEY, LINK_KEY, container_kind, parse_id};

/// How many objects of `document` equal each of `objects`, or `None` when a
/// recorded brush does not parse.
pub(super) fn count_in(document: &Document, objects: &[&ObjectText]) -> Option<Vec<usize>> {
    let brushes: Vec<Vec<Brush>> = objects
        .iter()
        .map(|object| read_brushes(object))
        .collect::<Option<_>>()?;
    let shapes: Vec<Shape<'_>> = objects
        .iter()
        .zip(&brushes)
        .map(|(object, brushes)| shape(object, brushes))
        .collect::<Option<_>>()?;
    Some(count(document, &shapes))
}

/// A recorded object's brush text read back into faces.
fn read_brushes(object: &ObjectText) -> Option<Vec<Brush>> {
    let texts: Vec<&str> = match object {
        ObjectText::Entity { brushes, .. } => brushes.iter().map(String::as_str).collect(),
        ObjectText::Brush { text, .. } => vec![text.as_str()],
        ObjectText::Link { .. } => Vec::new(),
    };
    texts.into_iter().map(read_brush).collect()
}

/// One brush's text, parsed inside a stand-in entity.
fn read_brush(text: &str) -> Option<Brush> {
    let mut wrapped = String::from("{\n");
    wrapped.push_str(text);
    if !text.ends_with('\n') {
        wrapped.push('\n');
    }
    wrapped.push_str("}\n");
    let mut document = Document::parse(wrapped).ok()?;
    let mut entity = document.entities.pop()?;
    if entity.brushes.len() != 1 || !entity.properties.is_empty() {
        return None;
    }
    entity.edit().brushes.pop()
}

/// An object in a form that compares by value and ignores order.
enum Shape<'a> {
    Entity {
        keys: Vec<(&'a str, &'a str)>,
        /// `None`: recorded without brushes, so keys decide alone.
        brushes: Option<Vec<BrushKey<'a>>>,
    },
    Brush(BrushKey<'a>),
    Link {
        group: u64,
        was: Option<&'a str>,
    },
}

/// A brush as its set of faces.
#[derive(Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct BrushKey<'a>(Vec<FaceKey<'a>>);

/// A face by its three points and its surface, numbers by value.
#[derive(Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct FaceKey<'a> {
    points: [[u64; 3]; 3],
    texture: &'a str,
    fields: Vec<FieldKey<'a>>,
}

#[derive(Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum FieldKey<'a> {
    Number(u64),
    Word(&'a str),
}

fn shape<'a>(object: &'a ObjectText, brushes: &'a [Brush]) -> Option<Shape<'a>> {
    Some(match object {
        ObjectText::Entity { keys, .. } => Shape::Entity {
            keys: sorted_keys(keys),
            brushes: (!brushes.is_empty()).then(|| brush_set(brushes)),
        },
        ObjectText::Brush { .. } => Shape::Brush(brush_key(brushes.first()?)),
        ObjectText::Link { group, was } => Shape::Link {
            group: *group,
            was: was.as_deref(),
        },
    })
}

fn sorted_keys(properties: &[(String, String)]) -> Vec<(&str, &str)> {
    let mut keys: Vec<(&str, &str)> = properties
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    keys.sort_unstable();
    keys
}

fn brush_set(brushes: &[Brush]) -> Vec<BrushKey<'_>> {
    let mut keys: Vec<BrushKey<'_>> = brushes.iter().map(brush_key).collect();
    keys.sort_unstable();
    keys
}

fn brush_key(brush: &Brush) -> BrushKey<'_> {
    let mut faces: Vec<FaceKey<'_>> = brush.faces.iter().map(face_key).collect();
    faces.sort_unstable();
    faces.dedup();
    BrushKey(faces)
}

fn face_key(face: &Face) -> FaceKey<'_> {
    FaceKey {
        points: face
            .points
            .map(|point| [number(point.x), number(point.y), number(point.z)]),
        texture: face.surface.texture.as_str(),
        fields: face
            .surface
            .fields
            .iter()
            .map(|field| match field {
                SurfaceField::Number(value) => FieldKey::Number(number(*value)),
                SurfaceField::Word(word) => FieldKey::Word(word.as_str()),
            })
            .collect(),
    }
}

/// A parsed number's bits, `-0` as `0`. The parser refuses non-finite
/// numbers, so equal bits are equal values.
fn number(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

/// How many entities or brushes of `document` equal each shape.
fn count<'a>(document: &'a Document, shapes: &[Shape<'a>]) -> Vec<usize> {
    let mut found = vec![0; shapes.len()];
    let mut by_keys: HashMap<&[(&str, &str)], Vec<usize>> = HashMap::new();
    let mut by_brush: HashMap<&BrushKey<'a>, Vec<usize>> = HashMap::new();
    for (at, shape) in shapes.iter().enumerate() {
        match shape {
            Shape::Entity { keys, .. } => by_keys.entry(keys.as_slice()).or_default().push(at),
            Shape::Brush(key) => by_brush.entry(key).or_default().push(at),
            Shape::Link { group, was } => {
                found[at] = usize::from(keeps_link(document, *group, *was));
            }
        }
    }
    for entity in &document.entities {
        if !by_keys.is_empty()
            && let Some(wanted) = by_keys.get(sorted_keys(&entity.properties).as_slice())
        {
            let mut held: Option<Vec<BrushKey<'a>>> = None;
            for &at in wanted {
                let Shape::Entity { brushes, .. } = &shapes[at] else {
                    continue;
                };
                let same = match brushes {
                    None => true,
                    Some(recorded) => {
                        let current: &Vec<BrushKey<'a>> =
                            held.get_or_insert_with(|| brush_set(&entity.brushes));
                        current == recorded
                    }
                };
                if same {
                    found[at] += 1;
                }
            }
        }
        if !by_brush.is_empty() {
            for brush in &entity.brushes {
                if let Some(wanted) = by_brush.get(&brush_key(brush)) {
                    for &at in wanted {
                        found[at] += 1;
                    }
                }
            }
        }
    }
    found
}

/// Whether group `group` still follows what a write that took it off link
/// `was` left it. A group on no link before the write was given one, so it
/// must still share its id. A group the file no longer holds was not put
/// back: TrenchBroom renews the ids of groups inside linked copies.
fn keeps_link(document: &Document, group: u64, was: Option<&str>) -> bool {
    let groups = || {
        let entities = document.entities.iter();
        entities.filter(|entity| container_kind(entity) == Some(ContainerKind::Group))
    };
    let Some(held) = groups().find(|held| held.property(ID_KEY).and_then(parse_id) == Some(group))
    else {
        return true;
    };
    let link = held.property(LINK_KEY).filter(|id| !id.is_empty());
    match was {
        Some(was) => link != Some(was),
        None => {
            link.is_some()
                && groups()
                    .filter(|other| other.property(LINK_KEY) == link)
                    .count()
                    > 1
        }
    }
}
