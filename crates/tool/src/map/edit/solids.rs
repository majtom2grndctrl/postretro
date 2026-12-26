//! Operations that make or reshape brushes from exact solids. Each records
//! the solid its brush must read back as, so the verify compares the
//! written text with the plan exactly.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::ops::Refused;
use super::{Post, Transaction};
use crate::map::document::{Face, NodeId};
use crate::map::exact::{Q, Solid};

impl Transaction<'_> {
    /// Append a brush holding `faces`, the solid `solid`, after entity
    /// `entity`'s last brush. Returns the new brush's id.
    pub(crate) fn add_brush(
        &mut self,
        entity: NodeId,
        faces: Vec<Face>,
        solid: Solid,
    ) -> Result<NodeId, Refused> {
        let brush = self.doc.new_brush(faces);
        let id = brush.id;
        self.entity_mut(entity)
            .ok_or("the entity the brush goes into is gone")?
            .edit()
            .push_brush(brush);
        self.require(Post::Present(id));
        self.require(Post::Shape {
            brush: id,
            solid: Box::new(solid),
        });
        Ok(id)
    }

    /// Give brush `id` the faces `faces`, the solid `solid`. It keeps its
    /// place, its label and the text around it.
    pub(crate) fn reshape_brush(
        &mut self,
        id: NodeId,
        faces: Vec<Face>,
        solid: Solid,
    ) -> Result<(), Refused> {
        let (entity, held) = self.brush_position(id).ok_or("the brush is gone")?;
        self.doc.entities[entity].edit().brushes[held]
            .edit()
            .set_faces(faces);
        self.require(Post::Present(id));
        self.require(Post::Shape {
            brush: id,
            solid: Box::new(solid),
        });
        Ok(())
    }

    /// Put `pieces` where brush `id` stands, in order, and drop it. Returns
    /// each piece's id.
    pub(crate) fn split_brush(
        &mut self,
        id: NodeId,
        pieces: Vec<(Vec<Face>, Solid)>,
    ) -> Result<Vec<NodeId>, Refused> {
        let (entity, held) = self.brush_position(id).ok_or("the brush is gone")?;
        let mut brushes = Vec::with_capacity(pieces.len());
        let mut ids = Vec::with_capacity(pieces.len());
        let mut posts = Vec::with_capacity(pieces.len());
        for (faces, solid) in pieces {
            let brush = self.doc.new_brush(faces);
            ids.push(brush.id);
            posts.push(Post::Shape {
                brush: brush.id,
                solid: Box::new(solid),
            });
            brushes.push(brush);
        }
        self.doc.entities[entity].edit().splice_brush(held, brushes);
        self.require(Post::Absent(id));
        for (piece, post) in ids.iter().zip(posts) {
            self.require(Post::Present(*piece));
            self.require(post);
        }
        Ok(ids)
    }

    /// The written `brushes` must hold exactly `volume` between them.
    pub(crate) fn require_volume(&mut self, brushes: Vec<NodeId>, volume: Q) {
        self.require(Post::Volume { brushes, volume });
    }
}
