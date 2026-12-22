//! What an edit run's operations require of the result, and whether the
//! re-parsed text holds it.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use super::places::Places;
use crate::map::document::{Brush, Document, NodeId, Surface};
use crate::map::exact::{Q, Solid};

/// What the result must hold once written, checked against the re-parsed
/// text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Post {
    /// Entity `entity` holds `key` with `value`, or lacks it for `None`.
    Key {
        entity: NodeId,
        key: String,
        value: Option<String>,
    },
    /// The entity or brush is gone.
    Absent(NodeId),
    /// The entity or brush is there.
    Present(NodeId),
    /// Brush `brush` reads back, exactly, as `solid`.
    Shape { brush: NodeId, solid: Box<Solid> },
    /// The brushes' exact volumes sum to `volume`: a cut conserves volume.
    Volume { brushes: Vec<NodeId>, volume: Q },
    /// Face line `line` of brush `brush` carries texture `texture`.
    Texture {
        brush: NodeId,
        line: usize,
        texture: String,
    },
    /// Face line `line` of brush `brush` carries `surface`, by value.
    Surface {
        brush: NodeId,
        line: usize,
        surface: Box<Surface>,
    },
}

/// The requirements that stand.
#[derive(Default)]
pub(super) struct Posts {
    /// In the order made; `None` for one a later requirement replaced.
    made: Vec<Option<Post>>,
    /// Those on each node, so that recording one reads no other node's.
    on: HashMap<NodeId, Vec<usize>>,
}

impl Posts {
    /// Record `post`. The last operation on a node decides: a key's
    /// requirement replaces an earlier one on the same entity and key; a
    /// node's absence replaces every earlier requirement on it, keys
    /// included; its presence replaces an earlier absence.
    pub(super) fn require(&mut self, post: Post) {
        let at = self.made.len();
        for &node in post.nodes() {
            let on = self.on.entry(node).or_default();
            on.retain(|&earlier| {
                let held = &mut self.made[earlier];
                if held.as_ref().is_some_and(|held| post.replaces(held)) {
                    *held = None;
                }
                held.is_some()
            });
            on.push(at);
        }
        self.made.push(Some(post));
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &Post> {
        self.made.iter().flatten()
    }
}

impl Post {
    /// The nodes it says something of.
    fn nodes(&self) -> &[NodeId] {
        match self {
            Self::Key { entity: node, .. }
            | Self::Absent(node)
            | Self::Present(node)
            | Self::Shape { brush: node, .. }
            | Self::Texture { brush: node, .. }
            | Self::Surface { brush: node, .. } => std::slice::from_ref(node),
            Self::Volume { brushes, .. } => brushes,
        }
    }

    /// Whether it replaces `held`, an earlier one on the same node.
    fn replaces(&self, held: &Self) -> bool {
        match (self, held) {
            (Self::Absent(_), _)
            | (Self::Present(_), Self::Absent(_))
            | (Self::Shape { .. }, Self::Shape { .. }) => true,
            (Self::Key { key, .. }, Self::Key { key: other, .. }) => key == other,
            (
                Self::Texture { line, .. } | Self::Surface { line, .. },
                Self::Texture { line: other, .. } | Self::Surface { line: other, .. },
            ) => line == other,
            _ => false,
        }
    }

    /// Whether it holds in `reparsed`. The re-parse numbers its nodes
    /// afresh, so a node is found by its place in `doc`, which
    /// `structure_fault` has matched to `reparsed` entity for entity and
    /// brush for brush. A key and a present node are read in `reparsed` at that
    /// place; an absent node has no place, so its absence is read in `doc` and
    /// carries over through that match.
    pub(super) fn holds(&self, doc: &Document, places: &Places, reparsed: &Document) -> bool {
        match self {
            Post::Key { entity, key, value } => places
                .entity(doc, *entity)
                .and_then(|position| reparsed.entities.get(position))
                .is_some_and(|entity| entity.property(key) == value.as_deref()),
            Post::Absent(id) => {
                places.entity(doc, *id).is_none() && places.brush(doc, *id).is_none()
            }
            Post::Shape { brush, solid } => reparsed_brush(doc, places, reparsed, *brush)
                .and_then(|held| Solid::of_brush(held).ok())
                .is_some_and(|read| read.same_as(solid)),
            Post::Volume { brushes, volume } => {
                let mut sum = <Q as num_traits::Zero>::zero();
                for &brush in brushes {
                    match reparsed_brush(doc, places, reparsed, brush)
                        .and_then(|held| Solid::of_brush(held).ok())
                    {
                        Some(read) => sum += read.volume,
                        None => return false,
                    }
                }
                &sum == volume
            }
            Post::Texture {
                brush,
                line,
                texture,
            } => reparsed_brush(doc, places, reparsed, *brush)
                .and_then(|held| held.faces.get(*line))
                .is_some_and(|face| &face.surface.texture == texture),
            Post::Surface {
                brush,
                line,
                surface,
            } => reparsed_brush(doc, places, reparsed, *brush)
                .and_then(|held| held.faces.get(*line))
                .is_some_and(|face| face.surface == **surface),
            Post::Present(id) => match places.entity(doc, *id) {
                Some(position) => reparsed.entities.get(position).is_some(),
                None => places.brush(doc, *id).is_some_and(|(entity, held)| {
                    reparsed
                        .entities
                        .get(entity)
                        .is_some_and(|entity| held < entity.brushes.len())
                }),
            },
        }
    }
}

/// Brush `id` of `doc` as `reparsed` holds it, at the same place.
fn reparsed_brush<'a>(
    doc: &Document,
    places: &Places,
    reparsed: &'a Document,
    id: NodeId,
) -> Option<&'a Brush> {
    let (entity, held) = places.brush(doc, id)?;
    reparsed.entities.get(entity)?.brushes.get(held)
}
