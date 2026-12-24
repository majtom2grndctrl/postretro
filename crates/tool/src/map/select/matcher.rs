//! Terms made ready to test objects against, with the suggestions a term
//! that names nothing gives, and the test itself.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::{BTreeSet, HashSet};

use super::glob::{Glob, holds_wildcard};
use super::suggest::close_matches;
use super::term::Term;
use super::{Kind, Suggestion};
use crate::map::geometry::{Hull, ON_PLANE_EPSILON};
use crate::map::index::descriptor::{self, Address, GroupPath};
use crate::map::index::{Ambiguous, Index, LABEL_KEY, NAME_KEY, Several};
use crate::map::view::{Bounds, ObjectId};

/// A term ready to test objects against.
pub(super) enum Matcher {
    Set(HashSet<ObjectId>),
    Class(Glob),
    Kind(Kind),
    Key {
        key: String,
        value: Option<Glob>,
    },
    Texture {
        glob: Glob,
        faces: bool,
    },
    InsideAny(Vec<usize>),
    InRegion(usize),
    Group {
        glob: Glob,
        scope: Option<usize>,
    },
    Layer(Glob),
    /// The box, and its hull when it has volume.
    Bounds(Option<Box<Hull>>, Bounds),
    Scoped {
        group: usize,
        inner: Box<Matcher>,
    },
    Nothing,
}

fn one_group(index: &Index<'_>, scope: &GroupPath) -> Result<Option<usize>, Ambiguous> {
    let groups = index.resolve_group(scope)?;
    match groups.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(*one)),
        _ => Err(Ambiguous::groups(groups)),
    }
}

pub(super) fn prepare(
    index: &Index<'_>,
    term: &Term,
    scope: Option<usize>,
    face_mode: bool,
    suggestions: &mut Vec<Suggestion>,
) -> Result<Matcher, Ambiguous> {
    let view = &index.view;
    let mut suggest = |what: &'static str, typed: &str, known: Vec<&str>| {
        suggestions.push(Suggestion {
            what,
            typed: typed.to_string(),
            close: close_matches(typed, known),
            by_glob: None,
        });
    };
    let entities = || {
        (0..view.entities.len())
            .map(|e| view.entity(e))
            .chain(view.worldspawn_entity())
    };
    Ok(match term {
        Term::Printed(objects) => Matcher::Set(objects.iter().copied().collect()),
        Term::Descriptor(address) => {
            let objects = index.resolve(address)?;
            if objects.is_empty() {
                let known = |key: &str| -> Vec<&str> {
                    let mut values: Vec<&str> = entities()
                        .filter_map(|e| e.property(key))
                        .filter(|v| !v.is_empty())
                        .collect();
                    values.sort_unstable();
                    values.dedup();
                    values
                };
                match address {
                    Address::Label(label) if holds_wildcard(label) => {
                        suggestions.push(Suggestion {
                            what: "label",
                            typed: label.clone(),
                            close: Vec::new(),
                            by_glob: Some(format!("key:{LABEL_KEY}={label}")),
                        });
                    }
                    Address::Label(label) => suggest("label", label, known(LABEL_KEY)),
                    Address::Name(name) => suggest("name", name, known(NAME_KEY)),
                    Address::Region(name) => suggest("region", name, region_names(index)),
                    _ => {}
                }
            }
            Matcher::Set(objects.into_iter().collect())
        }
        Term::Class(glob) => {
            let mut classes: Vec<&str> = entities().map(|e| e.classname()).collect();
            classes.sort_unstable();
            classes.dedup();
            if !classes.iter().any(|class| glob.matches(class)) {
                suggest("class", &glob.text(), classes);
            }
            Matcher::Class(glob.clone())
        }
        Term::Kind(kind) => Matcher::Kind(*kind),
        Term::Key { key, value } => {
            let mut keys: Vec<&str> = entities()
                .flat_map(|e| e.properties.iter().map(|(k, _)| k.as_str()))
                .collect();
            keys.sort_unstable();
            keys.dedup();
            if !keys.contains(&key.as_str()) {
                suggest("key", key, keys);
            }
            Matcher::Key {
                key: key.clone(),
                value: value.clone(),
            }
        }
        Term::Texture(glob) => {
            let mut textures: BTreeSet<&str> = BTreeSet::new();
            for face in 0..view.faces.len() {
                textures.insert(index.face_texture(face));
            }
            if !textures.iter().any(|texture| glob.matches(texture)) {
                suggest("texture", &glob.text(), textures.into_iter().collect());
            }
            Matcher::Texture {
                glob: glob.clone(),
                faces: face_mode,
            }
        }
        Term::Link(link) => Matcher::InsideAny(
            (0..view.groups.len())
                .filter(|&group| view.groups[group].link_id.as_deref() == Some(link.as_str()))
                .collect(),
        ),
        Term::In(text) => match region_named_or_described(index, text)? {
            Some(region) => Matcher::InRegion(region),
            None => {
                suggest("region", text, region_names(index));
                Matcher::Nothing
            }
        },
        Term::Group(glob) => Matcher::Group {
            glob: glob.clone(),
            scope,
        },
        // A layer holds a scope's objects through the scope's own layer.
        Term::Layer(glob) => Matcher::Layer(glob.clone()),
        Term::Bounds(bounds) => {
            Matcher::Bounds(Hull::of_box(bounds.min, bounds.max).map(Box::new), *bounds)
        }
        Term::Scoped {
            scope: path,
            typed,
            inner,
        } => match one_group(index, path)? {
            Some(group) => {
                let outside = suggestions.len();
                let inner = prepare(index, inner, Some(group), face_mode, suggestions)?;
                for suggestion in &mut suggestions[outside..] {
                    if let Some(term) = &mut suggestion.by_glob {
                        term.insert_str(0, typed);
                    }
                }
                Matcher::Scoped {
                    group,
                    inner: Box::new(inner),
                }
            }
            None => Matcher::Nothing,
        },
    })
}

fn region_names<'a>(index: &'a Index<'_>) -> Vec<&'a str> {
    index
        .meta
        .regions
        .iter()
        .filter_map(|region| region.name.as_deref())
        .collect()
}

/// `in:`'s region: by name first, else by descriptor, a descriptor the map
/// prints before the grammar reads the text.
pub(crate) fn region_named_or_described(
    index: &Index<'_>,
    text: &str,
) -> Result<Option<usize>, Ambiguous> {
    if let Some(region) = index.meta.region_named(text) {
        return Ok(Some(region));
    }
    let printed = index.printed(text);
    let objects = if printed.is_empty() {
        let Ok(address) = descriptor::parse(text) else {
            return Ok(None);
        };
        index.resolve(&address)?
    } else {
        printed
    };
    let regions: Vec<usize> = objects
        .iter()
        .filter_map(|&object| index.meta.region_for(object))
        .collect();
    match regions.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(*one)),
        _ => Err(Ambiguous {
            several: Several::Regions(text.to_string()),
            objects: regions
                .iter()
                .map(|&region| index.meta.regions[region].object)
                .collect(),
        }),
    }
}

pub(super) fn matches(index: &Index<'_>, matcher: &Matcher, object: ObjectId) -> bool {
    let view = &index.view;
    let entity = |object: ObjectId| match object {
        ObjectId::Entity(e) => Some(view.entity(e)),
        ObjectId::Worldspawn => view.worldspawn_entity(),
        _ => None,
    };
    match matcher {
        Matcher::Set(set) => set.contains(&object),
        Matcher::Class(glob) => entity(object).is_some_and(|e| glob.matches(e.classname())),
        Matcher::Kind(kind) => matches!(
            (kind, object),
            (Kind::Entity, ObjectId::Entity(_))
                | (Kind::Brush, ObjectId::Brush(_))
                | (Kind::Face, ObjectId::Face(_))
                | (Kind::Group, ObjectId::Group(_))
                | (Kind::Layer, ObjectId::Layer(_))
        ),
        Matcher::Key { key, value } => entity(object)
            .and_then(|e| e.property(key))
            .is_some_and(|held| value.as_ref().is_none_or(|glob| glob.matches(held))),
        Matcher::Texture { glob, faces } => match object {
            ObjectId::Face(face) if *faces => glob.matches(index.face_texture(face)),
            ObjectId::Brush(brush) if !*faces => view.brushes[brush]
                .faces
                .clone()
                .any(|face| glob.matches(index.face_texture(face))),
            _ => false,
        },
        Matcher::InsideAny(groups) => groups.iter().any(|&group| index.contains(group, object)),
        Matcher::InRegion(region) => index.meta.regions_of(view, object).contains(region),
        Matcher::Group { glob, scope } => view
            .enclosing_groups(object)
            .take_while(|&group| Some(group) != *scope)
            .any(|group| glob.matches(&view.groups[group].name)),
        Matcher::Layer(glob) => index
            .layer_of(object)
            .is_some_and(|layer| glob.matches(&view.layers[layer].name)),
        Matcher::Bounds(hull, bounds) => within_bounds(index, hull.as_deref(), bounds, object),
        Matcher::Scoped { group, inner } => {
            index.contains(*group, object) && matches(index, inner, object)
        }
        Matcher::Nothing => false,
    }
}

/// A solid needs positive-volume overlap with the box, so a flat box holds
/// none; a point entity needs its origin inside or on the box, flat or not.
fn within_bounds(
    index: &Index<'_>,
    hull: Option<&Hull>,
    bounds: &Bounds,
    object: ObjectId,
) -> bool {
    let view = &index.view;
    let brush_in = |brush: usize| {
        let Some(hull) = hull else {
            return false;
        };
        let brush = &view.brushes[brush];
        brush.hull.as_ref().is_some_and(|own| {
            (0..3).all(|axis| {
                brush.bounds.max[axis] > bounds.min[axis]
                    && bounds.max[axis] > brush.bounds.min[axis]
            }) && own.overlaps(hull)
        })
    };
    match object {
        ObjectId::Brush(brush) => brush_in(brush),
        ObjectId::Face(face) => brush_in(view.faces[face].brush),
        ObjectId::Entity(entity) => match view.entities[entity].origin {
            Some(origin) => (0..3).all(|axis| {
                origin[axis] >= bounds.min[axis] - ON_PLANE_EPSILON
                    && origin[axis] <= bounds.max[axis] + ON_PLANE_EPSILON
            }),
            None => view.entities[entity].brushes.clone().any(brush_in),
        },
        ObjectId::Region(region) => index.meta.regions[region]
            .entities
            .iter()
            .any(|&entity| view.entities[entity].brushes.clone().any(brush_in)),
        ObjectId::Worldspawn | ObjectId::Group(_) | ObjectId::Layer(_) => false,
    }
}
