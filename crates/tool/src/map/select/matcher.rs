//! Terms made ready to test objects against, with the suggestions a term
//! that names nothing gives, and the test itself.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::{BTreeSet, HashSet};

use super::glob::{Glob, holds_wildcard};
use super::suggest::close_matches;
use super::term::{Scope, Term};
use super::{Idle, Kind, Suggestion, not};
use crate::map::geometry::{Hull, ON_PLANE_EPSILON};
use crate::map::index::descriptor::{self, Address};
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
    Texture(Glob),
    /// A face whose normal prints as this text.
    Normal(String),
    InRegion(usize),
    /// What groups and layers of a matching name hold; inside a scope, only
    /// the groups in it count.
    Members {
        glob: Glob,
        scope: Option<usize>,
    },
    /// The box, and its hull when it has volume.
    Bounds(Option<Box<Hull>>, Bounds),
    Scoped {
        group: usize,
        inner: Box<Matcher>,
    },
    /// What `inner` matches, and the groups and layers holding any of it.
    OrHolding {
        inner: Box<Matcher>,
        holders: HashSet<ObjectId>,
    },
    /// What the filter of a `not:` does not match.
    Not(Box<Matcher>),
    Nothing,
}

/// What making terms ready finds to say of them.
#[derive(Default)]
pub(super) struct Told {
    pub(super) suggestions: Vec<Suggestion>,
    pub(super) idle: Vec<Idle>,
}

impl Matcher {
    /// The objects a descriptor term's matcher names.
    pub(super) fn named(&self, index: &Index<'_>) -> Vec<ObjectId> {
        match self {
            Self::Set(set) => set.iter().copied().collect(),
            Self::Scoped { group, inner } => {
                let mut named = inner.named(index);
                named.retain(|&object| index.contains(*group, object));
                named
            }
            _ => Vec::new(),
        }
    }
}

fn one_group(index: &Index<'_>, scope: &Scope) -> Result<Option<usize>, Ambiguous> {
    let groups = match scope {
        Scope::Path(path) => index.resolve_group(path)?,
        Scope::Held(group) => return Ok(Some(*group)),
    };
    match groups.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(*one)),
        _ => Err(Ambiguous::groups(groups)),
    }
}

/// Make `term` ready. With `holders`, `in:` and `bounds:` also match a
/// group or layer that holds an object they match.
pub(super) fn prepare(
    index: &Index<'_>,
    term: &Term,
    scope: Option<usize>,
    holders: bool,
    told: &mut Told,
) -> Result<Matcher, Ambiguous> {
    let view = &index.view;
    let mut suggest = |what: &'static str, typed: &str, known: Vec<&str>| {
        told.suggestions.push(Suggestion {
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
        Term::Printed(objects) | Term::Bound(objects) => {
            Matcher::Set(objects.iter().copied().collect())
        }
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
                        told.suggestions.push(Suggestion {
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
            Matcher::Texture(glob.clone())
        }
        Term::Normal(axis) => Matcher::Normal(axis.clone()),
        Term::Link(_) | Term::Group(_) | Term::Layer(_) => {
            let named = containers(index, term);
            if named.is_empty() {
                let groups = || view.groups.iter();
                match term {
                    Term::Link(link) => {
                        let ids = groups().filter_map(|group| group.link_id.as_deref());
                        suggest("link", link, ids.collect());
                    }
                    Term::Group(glob) => {
                        let names = groups().map(|group| group.name.as_str());
                        suggest("group", &glob.text(), names.collect());
                    }
                    Term::Layer(glob) => {
                        suggest("layer", &glob.text(), layer_names(index).collect());
                    }
                    _ => {}
                }
            }
            Matcher::Set(named.into_iter().collect())
        }
        Term::Members(glob) => {
            let names: Vec<&str> = view
                .groups
                .iter()
                .map(|group| group.name.as_str())
                .chain(layer_names(index))
                .collect();
            if !names.iter().any(|name| glob.matches(name)) {
                suggest("group or layer", &glob.text(), names);
            }
            Matcher::Members {
                glob: glob.clone(),
                scope,
            }
        }
        Term::In(text) => match region_named_or_described(index, text)? {
            Some(region) => or_holding(index, Matcher::InRegion(region), holders),
            None => {
                suggest("region", text, region_names(index));
                Matcher::Nothing
            }
        },
        Term::Bounds(bounds) => {
            let hull = Hull::of_box(bounds.min, bounds.max).map(Box::new);
            or_holding(index, Matcher::Bounds(hull, *bounds), holders)
        }
        Term::Scoped {
            scope: path,
            typed,
            inner,
        } => match one_group(index, path)? {
            Some(group) => {
                let outside = told.suggestions.len();
                let inner = prepare(index, inner, Some(group), holders, told)?;
                for suggestion in &mut told.suggestions[outside..] {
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
        Term::Not { filter, inner } => {
            let mut of_filter = Told::default();
            let held = prepare(index, inner, scope, holders, &mut of_filter)?;
            let idle = not::idle(index, filter, (inner, &held), &of_filter.suggestions);
            told.idle.extend(idle);
            Matcher::Not(Box::new(held))
        }
    })
}

/// The groups or layers a `group:`, `layer:` or `link:` term names; none
/// for any other term.
pub(super) fn containers(index: &Index<'_>, term: &Term) -> Vec<ObjectId> {
    let view = &index.view;
    let groups = |keep: &dyn Fn(usize) -> bool| {
        (0..view.groups.len())
            .filter(|&group| keep(group))
            .map(ObjectId::Group)
            .collect()
    };
    match term {
        Term::Link(link) => {
            groups(&|group| view.groups[group].link_id.as_deref() == Some(link.as_str()))
        }
        Term::Group(glob) => groups(&|group| glob.matches(&view.groups[group].name)),
        Term::Layer(glob) => (0..view.layers.len())
            .filter(|&layer| glob.matches(&view.layers[layer].name))
            .map(ObjectId::Layer)
            .collect(),
        _ => Vec::new(),
    }
}

fn layer_names<'a>(index: &'a Index<'_>) -> impl Iterator<Item = &'a str> {
    index.view.layers.iter().map(|layer| layer.name.as_str())
}

/// `inner`, matching the groups and layers that hold what it matches too
/// when `holders` asks for them.
fn or_holding(index: &Index<'_>, inner: Matcher, holders: bool) -> Matcher {
    if !holders {
        return inner;
    }
    let mut held_by = HashSet::new();
    for object in index.view.objects() {
        // A face counts through its brush.
        if matches!(object, ObjectId::Entity(_) | ObjectId::Brush(_))
            && matches(index, &inner, object)
        {
            held_by.extend(index.view.enclosing_groups(object).map(ObjectId::Group));
            held_by.extend(index.layer_of(object).map(ObjectId::Layer));
        }
    }
    Matcher::OrHolding {
        inner: Box::new(inner),
        holders: held_by,
    }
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
        Matcher::Texture(glob) => match object {
            ObjectId::Face(face) => glob.matches(index.face_texture(face)),
            ObjectId::Brush(brush) => view.brushes[brush]
                .faces
                .clone()
                .any(|face| glob.matches(index.face_texture(face))),
            _ => false,
        },
        Matcher::Normal(axis) => {
            matches!(object, ObjectId::Face(face) if index.face_normal(face) == axis)
        }
        Matcher::InRegion(region) => index.meta.regions_of(view, object).contains(region),
        Matcher::Members { glob, scope } => {
            view.enclosing_groups(object)
                .take_while(|&group| Some(group) != *scope)
                .any(|group| glob.matches(&view.groups[group].name))
                || index
                    .layer_of(object)
                    .is_some_and(|layer| glob.matches(&view.layers[layer].name))
        }
        Matcher::Bounds(hull, bounds) => within_bounds(index, hull.as_deref(), bounds, object),
        Matcher::Scoped { group, inner } => {
            index.contains(*group, object) && matches(index, inner, object)
        }
        Matcher::OrHolding { inner, holders } => {
            holders.contains(&object) || matches(index, inner, object)
        }
        Matcher::Not(filter) => !matches(index, filter, object),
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
