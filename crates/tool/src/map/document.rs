//! Lossless `.map` document: a tree of entities, keys, brushes and faces,
//! each holding the source text it came from and the text before it.
//! Printing the tree prints clean nodes verbatim, so an edit rewrites only
//! the nodes it changes; changed nodes print through `style`.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ops::Deref;
use std::rc::Rc;

use glam::DVec3;

use super::view::reading::{BrushReading, EntityReading};

mod mutate;
mod parse;
mod print;
mod reread;
mod shared;

use shared::Shared;

/// A parsed map. Every byte of the file belongs to exactly one node's text
/// or to the text between nodes, so an untouched tree prints the file back.
///
/// Trees share the nodes they hold alike, so cloning one to edit it copies
/// no node's text.
#[derive(Debug, Clone)]
pub(crate) struct Document {
    pub(crate) entities: Vec<Entity>,
    /// Text after the last entity.
    trailing: String,
    /// The line ending new or changed text takes: the file's own.
    pub(crate) newline: &'static str,
    /// Its lines end some in CRLF and some in LF, so an edit can turn which
    /// is most.
    mixed_endings: bool,
    /// The next unused [`NodeId`].
    next_id: u32,
}

/// An entity's or brush's identity for one run: kept through every change
/// to the tree, so an edit can tell which object of the result is which
/// object of the file as read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct NodeId(pub(crate) u32);

/// A tree's entities by node id: ids count up from 0.
pub(crate) struct ById<'d>(Vec<Option<&'d Entity>>);

impl<'d> ById<'d> {
    pub(crate) fn get(&self, id: NodeId) -> Option<&'d Entity> {
        self.0.get(id.0 as usize).copied().flatten()
    }
}

/// An entity in its place: what another node's edit can change of it, and
/// its body.
#[derive(Debug, Clone)]
pub(crate) struct Entity {
    pub(crate) id: NodeId,
    /// Text before the entity's `// entity N` comment or opening brace.
    pub(crate) lead: String,
    /// The `// entity N` comment directly above the opening brace.
    pub(crate) label: Option<Label>,
    body: Shared<Body, EntityReading>,
}

/// An entity from its opening brace through its closing one.
#[derive(Debug, Clone)]
pub(crate) struct Body {
    /// Keys and values in file order, quotes stripped.
    pub(crate) properties: Vec<(String, String)>,
    pub(crate) brushes: Vec<Brush>,
    /// Per property, same order: its source.
    pub(crate) property_text: Vec<Node>,
    /// Keys and brushes in the order the file holds them.
    pub(crate) order: Vec<Part>,
    /// The opening brace line.
    pub(crate) open: String,
    /// Text after the last key or brush, before the closing brace line.
    pub(crate) tail: String,
    /// The closing brace line.
    pub(crate) close: String,
}

/// One key or brush of an entity, by index into its lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Property(usize),
    Brush(usize),
}

/// A node's source: the text before it (blank lines, comments) and its own
/// lines. `text` is `None` once the node changed; `style` then prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Node {
    pub(crate) lead: String,
    pub(crate) text: Option<String>,
}

/// A brush in its place, as [`Entity`].
#[derive(Debug, Clone)]
pub(crate) struct Brush {
    pub(crate) id: NodeId,
    /// Text before the label or opening brace.
    pub(crate) lead: String,
    /// The `// brush N` comment directly above the opening brace.
    pub(crate) label: Option<Label>,
    block: Shared<Block, BrushReading>,
}

/// A brush from its opening brace through its closing one.
#[derive(Debug, Clone)]
pub(crate) struct Block {
    pub(crate) faces: Vec<Face>,
    /// The opening brace line.
    pub(crate) open: String,
    /// Text after the last face, before the closing brace line.
    pub(crate) tail: String,
    /// The closing brace line.
    pub(crate) close: String,
}

/// A `// brush N` or `// entity N` comment, the form TrenchBroom writes:
/// the line split around its number, so a renumbered comment keeps its
/// indentation and line ending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Label {
    /// Ends with any leading zeros of the number as written (`// brush 00`
    /// for `007`), so the comment prints back as read.
    pub(crate) before: Rc<str>,
    pub(crate) number: usize,
    pub(crate) after: Rc<str>,
}

#[derive(Debug, Clone)]
pub(crate) struct Face {
    pub(crate) points: [DVec3; 3],
    pub(crate) surface: Surface,
    pub(crate) source: Node,
}

/// Everything on a face line after its three points. Texels are placed in
/// world space, never relative to the face's points. Valve 220 states the two
/// texture axes here, so equal surfaces on one plane draw identically.
/// Standard does not: the compiler picks the axes from each face's own
/// normal, so equal surfaces draw alike only where both normals pick the same
/// axis (`merge_brushes/rule.rs`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Surface {
    /// The texture name, quotes stripped.
    pub(crate) texture: String,
    /// The tokens after the name, in order: axes, offsets, rotation, scales
    /// and any trailing surface fields.
    pub(crate) fields: Vec<SurfaceField>,
}

/// A surface token. Numbers compare by value, so `0`, `-0` and `0.0` agree.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SurfaceField {
    Number(f64),
    Word(String),
}

impl Surface {
    /// Whether the line states its texture axes (Valve 220) rather than
    /// leaving them to the face normal (Standard).
    pub(crate) fn states_axes(&self) -> bool {
        self.fields.first() == Some(&SurfaceField::Word("[".to_string()))
    }
}

/// Why a file is not a map this tool edits.
#[derive(Debug, PartialEq)]
pub(crate) struct ParseError {
    /// 1-based; `None` when the fault is the whole file's.
    pub(crate) line: Option<usize>,
    pub(crate) message: String,
}

impl ParseError {
    fn whole_file(message: &str) -> Self {
        Self {
            line: None,
            message: message.to_string(),
        }
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(formatter, "line {line}: {}", self.message),
            None => formatter.write_str(&self.message),
        }
    }
}

impl Deref for Entity {
    type Target = Body;

    fn deref(&self) -> &Body {
        &self.body
    }
}

impl Deref for Brush {
    type Target = Block;

    fn deref(&self) -> &Block {
        &self.block
    }
}

impl Entity {
    /// Whether the parser read the body and no edit changed it since.
    pub(crate) fn as_parsed(&self) -> bool {
        self.body.is_parsed()
    }

    /// Whether `other` holds the same body, not merely an equal one: a quick
    /// answer that no edit changed it.
    pub(crate) fn shares_body(&self, other: &Self) -> bool {
        self.body.is(&other.body)
    }

    /// The entity's body, to change, in this tree alone.
    pub(crate) fn edit(&mut self) -> &mut Body {
        self.body.edit()
    }

    /// What a [`View`](super::view::View) reads of the entity.
    pub(crate) fn reading(&self) -> &EntityReading {
        self.body.reading(EntityReading::of)
    }
}

impl Brush {
    /// As [`Entity::shares_body`].
    pub(crate) fn shares_block(&self, other: &Self) -> bool {
        self.block.is(&other.block)
    }

    /// Whether the two state the same faces in the same order.
    pub(crate) fn reads_as(&self, other: &Self) -> bool {
        self.shares_block(other)
            || self.faces.len() == other.faces.len()
                && self
                    .faces
                    .iter()
                    .zip(&other.faces)
                    .all(|(a, b)| (a.points, &a.surface) == (b.points, &b.surface))
    }

    /// Hold `other`'s faces, as it prints them.
    pub(crate) fn hold(&mut self, other: &Self) {
        self.block = other.block.clone();
    }

    /// Whether the parser read the block and no edit changed it since.
    pub(crate) fn as_parsed(&self) -> bool {
        self.block.is_parsed()
    }

    /// The brush's block, to change, in this tree alone.
    pub(crate) fn edit(&mut self) -> &mut Block {
        self.block.edit()
    }

    /// What a [`View`](super::view::View) reads of the brush.
    pub(crate) fn reading(&self) -> &BrushReading {
        self.block.reading(BrushReading::of)
    }
}

impl Body {
    /// The value stored under `key`. A key appears once: the parser refuses
    /// an entity that repeats one.
    pub(crate) fn property(&self, key: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn classname(&self) -> &str {
        self.property("classname").unwrap_or_default()
    }
}

impl Document {
    /// A map of nothing, which no file holds: the base of a map that two
    /// sides both added.
    pub(crate) fn empty() -> Self {
        Self {
            entities: Vec::new(),
            trailing: String::new(),
            newline: "\n",
            mixed_endings: false,
            next_id: 0,
        }
    }

    /// Each entity by its node id, for an edit that pairs entities of two
    /// trees without a scan per entity.
    pub(crate) fn entities_by_id(&self) -> ById<'_> {
        let mut by_id = vec![None; self.next_id as usize];
        for entity in &self.entities {
            by_id[entity.id.0 as usize] = Some(entity);
        }
        ById(by_id)
    }

    pub(crate) fn brush_count(&self) -> usize {
        self.entities
            .iter()
            .map(|entity| entity.brushes.len())
            .sum()
    }
}
