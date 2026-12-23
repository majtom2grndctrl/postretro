//! Selections: one or more terms, each one shell word, all of which must
//! match. Descriptors select the objects they name; filter terms narrow.
//! Faces are selected only by a face descriptor or `kind:face`.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod glob;
pub(crate) mod suggest;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashSet};

use glob::{Glob, holds_wildcard};
use suggest::close_matches;

use crate::map::geometry::{Hull, ON_PLANE_EPSILON};
use crate::map::index::descriptor::{self, Address, GroupPath, Malformed, shell_word};
use crate::map::index::{Ambiguous, Index, LABEL_KEY, NAME_KEY, Several, number};
use crate::map::view::{Bounds, ObjectId};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Entity,
    Brush,
    Face,
    Group,
    Layer,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Term {
    /// A word equal to a descriptor some map prints: the objects this map
    /// prints it for, none when only another map does.
    Printed(Vec<ObjectId>),
    Descriptor(Address),
    Class(Glob),
    Kind(Kind),
    Key {
        key: String,
        value: Option<Glob>,
    },
    Texture(Glob),
    Link(String),
    /// A region's name or descriptor, read when the selection runs.
    In(String),
    Group(Glob),
    Layer(Glob),
    Bounds(Bounds),
    /// `<group>/<term>`: the term's objects inside the group.
    Scoped {
        scope: GroupPath,
        /// The scope as typed, its last `/` included.
        typed: String,
        inner: Box<Term>,
    },
}

/// A term that names nothing in the map, and the values it may have meant.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Suggestion {
    /// What the term names: `class`, `key`, `texture`, `region`, `label` or
    /// `name`.
    pub(crate) what: &'static str,
    pub(crate) typed: String,
    pub(crate) close: Vec<String>,
    /// For a `label:` holding a wildcard, which it matches literally: the
    /// term that matches labels by glob, in the scope typed.
    pub(crate) by_glob: Option<String>,
}

impl std::fmt::Display for Suggestion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "no {} `{}` in the map", self.what, self.typed)?;
        if !self.close.is_empty() {
            let quoted: Vec<String> = self
                .close
                .iter()
                .map(|value| format!("`{value}`"))
                .collect();
            write!(formatter, "; did you mean {}?", quoted.join(", "))?;
        }
        if let Some(term) = &self.by_glob {
            write!(
                formatter,
                "; `label:` takes no wildcard, so select {}",
                shell_word(term)
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Selection {
    /// File order.
    pub(crate) objects: Vec<ObjectId>,
    pub(crate) suggestions: Vec<Suggestion>,
}

/// A selection word as typed. Each map reads it in [`terms`], since a
/// descriptor one map prints may be text the grammar cannot read.
#[derive(Debug, Clone)]
pub(crate) struct Word {
    pub(crate) text: String,
}

/// A selection's words, unread until [`check`] and [`terms`].
pub(crate) fn words<S: AsRef<str>>(typed: &[S]) -> Vec<Word> {
    typed
        .iter()
        .map(|word| Word {
            text: word.as_ref().to_string(),
        })
        .collect()
}

/// What a map prints `text` for, when it prints it.
type Printed<'p> = &'p dyn Fn(&str) -> Option<Vec<ObjectId>>;

/// The first word no map in `indices` reads, by printed text or grammar:
/// exit status 2.
pub(crate) fn check(words: &[Word], indices: &[Index<'_>]) -> Result<(), Malformed> {
    let printed = |text: &str| {
        indices
            .iter()
            .any(|index| !index.printed(text).is_empty())
            .then(Vec::<ObjectId>::new)
    };
    for word in words {
        read(&word.text, &printed)?;
    }
    Ok(())
}

/// The terms one map reads `words` as. Text equal to a descriptor the map
/// prints selects that object before the grammar reads it, the whole word
/// first and then what follows each `/` of a scope, so every printed
/// descriptor selects its object again, inside a scope too, a classname
/// the grammar cannot parse included. A word only another map reads names
/// nothing here.
pub(crate) fn terms(index: &Index<'_>, words: &[Word]) -> Vec<Term> {
    let printed = |text: &str| {
        let objects = index.printed(text);
        (!objects.is_empty()).then_some(objects)
    };
    words
        .iter()
        .map(|word| read(&word.text, &printed).unwrap_or(Term::Printed(Vec::new())))
        .collect()
}

/// Parse one term by the grammar alone, as no map prints it.
#[cfg(test)]
pub(crate) fn parse(word: &str) -> Result<Term, Malformed> {
    read(word, &|_| None)
}

/// Read one term: printed text first, then the grammar.
fn read(word: &str, printed: Printed<'_>) -> Result<Term, Malformed> {
    if let Some(objects) = printed(word) {
        return Ok(Term::Printed(objects));
    }
    let malformed = || Malformed(format!("`{word}` is not a descriptor or selection term"));
    let is_term = |text: &str| printed(text).is_some();
    if let Some((path, rest)) = descriptor::split_group_path_where(word, &is_term)? {
        return Ok(match rest {
            None => Term::Descriptor(Address::Group(path)),
            Some(rest) => Term::Scoped {
                scope: path,
                typed: word[..word.len() - rest.len()].to_string(),
                // The error names the word as typed, scope and all.
                inner: Box::new(read(rest, printed).map_err(|_| malformed())?),
            },
        });
    }
    let nonempty = |value: &str| {
        (!value.is_empty())
            .then(|| value.to_string())
            .ok_or_else(malformed)
    };
    if let Some(value) = word.strip_prefix("class:") {
        return Ok(Term::Class(Glob::new(&nonempty(value)?)));
    }
    if let Some(value) = word.strip_prefix("kind:") {
        return Ok(Term::Kind(match value {
            "entity" => Kind::Entity,
            "brush" => Kind::Brush,
            "face" => Kind::Face,
            "group" => Kind::Group,
            "layer" => Kind::Layer,
            _ => return Err(malformed()),
        }));
    }
    if let Some(value) = word.strip_prefix("key:") {
        let (key, glob) = match value.split_once('=') {
            Some((key, glob)) => (key, Some(Glob::new(glob))),
            None => (value, None),
        };
        return Ok(Term::Key {
            key: nonempty(key)?,
            value: glob,
        });
    }
    if let Some(value) = word.strip_prefix("texture:") {
        return Ok(Term::Texture(Glob::new(&nonempty(value)?)));
    }
    if let Some(value) = word.strip_prefix("link:") {
        return Ok(Term::Link(nonempty(value)?));
    }
    if let Some(value) = word.strip_prefix("in:") {
        return Ok(Term::In(nonempty(value)?));
    }
    if let Some(value) = word.strip_prefix("group:") {
        return Ok(Term::Group(Glob::new(&nonempty(value)?)));
    }
    if let Some(value) = word.strip_prefix("layer:") {
        return Ok(Term::Layer(Glob::new(&nonempty(value)?)));
    }
    if let Some(value) = word.strip_prefix("bounds:") {
        return number::parse_bounds(value)
            .map(Term::Bounds)
            .ok_or_else(malformed);
    }
    descriptor::parse_leaf(word).map(Term::Descriptor)
}

fn admits_faces(term: &Term) -> bool {
    match term {
        Term::Kind(Kind::Face) | Term::Descriptor(Address::Face { .. }) => true,
        Term::Printed(objects) => objects
            .iter()
            .any(|object| matches!(object, ObjectId::Face(_))),
        Term::Scoped { inner, .. } => admits_faces(inner),
        _ => false,
    }
}

fn names_a_set(term: &Term) -> bool {
    match term {
        Term::Printed(_) | Term::Descriptor(_) => true,
        Term::Scoped { inner, .. } => names_a_set(inner),
        _ => false,
    }
}

/// A term ready to test objects against.
enum Matcher {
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

/// Run a selection.
pub(crate) fn select(index: &Index<'_>, terms: &[Term]) -> Result<Selection, Ambiguous> {
    let face_mode = terms.iter().any(admits_faces);
    let mut selection = Selection::default();
    let mut matchers = Vec::with_capacity(terms.len());
    for term in terms {
        matchers.push(prepare(
            index,
            term,
            None,
            face_mode,
            &mut selection.suggestions,
        )?);
    }
    // A descriptor names the candidates; filters alone start from every
    // object a selection can reach without one.
    let candidates: Vec<ObjectId> = match terms.iter().find(|term| names_a_set(term)) {
        Some(term) => {
            let mut objects = Vec::new();
            collect_scoped(index, term, &mut objects)?;
            objects
        }
        None => index
            .objects()
            .filter(|object| match object {
                ObjectId::Face(_) => face_mode,
                ObjectId::Region(_) => false,
                _ => true,
            })
            .collect(),
    };
    let mut objects: Vec<ObjectId> = candidates
        .into_iter()
        .filter(|&object| {
            matchers
                .iter()
                .all(|matcher| matches(index, matcher, object))
        })
        .collect();
    objects.sort_by_key(|&object| index.file_order(object));
    objects.dedup();
    selection.objects = objects;
    Ok(selection)
}

/// The objects a descriptor term names, scoped or not, before filtering.
fn collect_scoped(
    index: &Index<'_>,
    term: &Term,
    out: &mut Vec<ObjectId>,
) -> Result<(), Ambiguous> {
    match term {
        Term::Printed(objects) => out.extend(objects),
        Term::Descriptor(address) => out.extend(index.resolve(address)?),
        Term::Scoped { inner, .. } => collect_scoped(index, inner, out)?,
        _ => {}
    }
    Ok(())
}

fn one_group(index: &Index<'_>, scope: &GroupPath) -> Result<Option<usize>, Ambiguous> {
    let groups = index.resolve_group(scope)?;
    match groups.as_slice() {
        [] => Ok(None),
        [one] => Ok(Some(*one)),
        _ => Err(Ambiguous::groups(groups)),
    }
}

fn prepare(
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

fn matches(index: &Index<'_>, matcher: &Matcher, object: ObjectId) -> bool {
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
