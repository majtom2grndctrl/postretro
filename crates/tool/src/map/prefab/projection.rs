//! How a face draws its texture, in a prefab's frame, whichever format
//! states it and wherever the instance stands.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use glam::{DVec2, DVec3};

use crate::map::document::{Face, SurfaceField};
use crate::map::edit::uv::{self, Alignment, drawn_scale};
use crate::map::merge_brushes::linked::Motion;

/// Texture coordinates as a function of the point in the prefab's frame:
/// `gradient · point + at_origin`, in texels.
#[derive(Debug, Clone, Copy)]
pub(super) struct Projection {
    gradient: [DVec3; 2],
    at_origin: DVec2,
}

impl Projection {
    /// How `face`, of an instance standing in `frame`, draws in the prefab's
    /// frame. `None` for a face no texture lies on.
    pub(super) fn of(face: &Face, frame: &Motion) -> Option<Self> {
        let axes = uv::texture_axes(face)?;
        let attributes = Alignment::read(&face.surface)?.attributes;
        let along = |at: usize| axes[at] / f64::from(drawn_scale(attributes.scale[at]));
        let gradient = [along(0), along(1)];
        let offset =
            |at: usize| gradient[at].dot(frame.translation) + f64::from(attributes.offset[at]);
        let back = frame.rotation.transpose();
        Some(Self {
            at_origin: DVec2::new(offset(0), offset(1)),
            gradient: gradient.map(|gradient| back * gradient),
        })
    }

    /// The texel at `point`.
    pub(super) fn at(&self, point: DVec3) -> DVec2 {
        DVec2::new(self.gradient[0].dot(point), self.gradient[1].dot(point)) + self.at_origin
    }

    /// How fast each coordinate runs along a face of normal `normal`: all of
    /// the gradient that is drawn. A Standard face states the rest too, and
    /// it changes when a turn picks another base plane.
    pub(super) fn drawn(&self, normal: DVec3) -> [DVec3; 2] {
        self.gradient
            .map(|gradient| gradient - normal * gradient.dot(normal))
    }
}

/// The fields of a face line after its scales: surface flags and the like.
pub(super) fn trailing(face: &Face) -> &[SurfaceField] {
    let after = uv::rotation_field(&face.surface) + 3;
    face.surface.fields.get(after..).unwrap_or_default()
}
