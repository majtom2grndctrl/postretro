// One frame's view for the sorted stage, and a unit's pieces projected
// through it: screen polygons clipped to the view, with their edge lines.
// See: context/lib/rendering_pipeline.md §7.3a

use std::ops::Range;

use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};

/// How far past the view's edge a unit still counts, as a share of the half
/// view: wider than any rounding between this clip and the rasterizer's.
const VIEW_MARGIN: f32 = 1.01;

/// Overlaps thinner than this in clip units, 0.02 of a 4K pixel, share no
/// pixel: units that meet along an edge only touch.
const TOUCH_TOLERANCE: f32 = 1.0e-5;

/// Doubled screen area under which a piece is edge-on and covers no pixel.
const MIN_DOUBLED_AREA: f32 = 1.0e-9;

/// A perspective `view_proj` with its eye, `[0, 1]` depth, near at 0.
#[derive(Debug, Clone, Copy)]
pub struct StageView {
    /// `view_proj` taking an offset from the eye. Rounding grows with the
    /// numbers projected: from world positions, two units that only touch come
    /// to overlap far from the origin, and the pair flickers.
    from_eye: Mat4,
    pub(super) eye: Vec3,
    /// Takes a plane normal to the weights of `(x, y, 1)` in clip units that
    /// give `normal . ray`, for the ray whose view depth is 1.
    ray_weights: Mat3,
}

impl StageView {
    pub fn new(view_proj: Mat4, eye: Vec3) -> Self {
        // Off the eye, clip `x * w`, `y * w` and `w` are these rows dotted
        // with the offset. A normal in their basis dots a ray as its weights
        // dot `(x, y, 1)`.
        let rows = Mat3::from_cols(
            view_proj.row(0).truncate(),
            view_proj.row(1).truncate(),
            view_proj.row(3).truncate(),
        );
        let inverse = rows.inverse();
        Self {
            // The whole projected eye, though a view centred on it leaves
            // only depth: a flat view must still show its units.
            from_eye: Mat4 {
                w_axis: view_proj * eye.extend(1.0),
                ..view_proj
            },
            eye,
            // A view that projects nothing orders by index alone.
            ray_weights: if inverse.is_finite() {
                inverse
            } else {
                Mat3::ZERO
            },
        }
    }

    /// Nearness, one over view depth, across the plane `normal . (p - eye) =
    /// -height`, as weights of `(x, y, 1)`. Linear on screen, so two planes
    /// compare anywhere by subtracting.
    pub(super) fn nearness(&self, normal: Vec3, height: f32) -> Vec3 {
        let weights = self.ray_weights * normal / -height;
        if weights.is_finite() {
            weights
        } else {
            Vec3::ZERO
        }
    }

    fn clip(&self, p: Vec3) -> Vec4 {
        self.from_eye * (p - self.eye).extend(1.0)
    }
}

/// One convex piece on screen. `span` indexes the shared corner and edge
/// lists of a [`ScreenPieces`].
#[derive(Debug, Clone)]
pub(super) struct ScreenPiece {
    span: Range<u32>,
    min: Vec2,
    max: Vec2,
}

/// The screen rectangle around a unit's shown pieces, on its own so that the
/// pairs which share no pixel, nearly all of them, cost one compare each.
#[derive(Debug, Clone, Copy)]
pub(super) struct ScreenBox {
    min: Vec2,
    max: Vec2,
}

impl ScreenBox {
    pub(super) fn around(pieces: &[ScreenPiece]) -> Self {
        pieces.iter().fold(
            Self {
                min: Vec2::INFINITY,
                max: Vec2::NEG_INFINITY,
            },
            |all, piece| Self {
                min: all.min.min(piece.min),
                max: all.max.max(piece.max),
            },
        )
    }

    /// Whether any piece of one could overlap a piece of the other: the
    /// compare [`ScreenPieces::overlap`] starts with, on boxes no smaller.
    #[inline]
    pub(super) fn meets(&self, other: &Self) -> bool {
        self.min.x < other.max.x
            && other.min.x < self.max.x
            && self.min.y < other.max.y
            && other.min.y < self.max.y
    }
}

/// Every pushed unit's pieces on screen, in shared buffers kept across frames.
#[derive(Debug, Default)]
pub(super) struct ScreenPieces {
    pieces: Vec<ScreenPiece>,
    corners: Vec<Vec2>,
    /// `corners[i]` to the next corner as a line, `xy . p + z` its distance
    /// inward.
    edges: Vec<Vec3>,
    clipped: Vec<Vec4>,
    clip_scratch: Vec<Vec4>,
}

/// What a piece leaves of itself on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Projected {
    /// Wholly outside the view.
    Outside,
    /// In view but edge-on.
    EdgeOn,
    /// In view, as the last piece.
    Shown,
}

impl ScreenPieces {
    pub(super) fn clear(&mut self) {
        self.pieces.clear();
        self.corners.clear();
        self.edges.clear();
    }

    pub(super) fn len(&self) -> u32 {
        self.pieces.len() as u32
    }

    pub(super) fn slice(&self, range: &Range<u32>) -> &[ScreenPiece] {
        &self.pieces[range.start as usize..range.end as usize]
    }

    fn corners_of(&self, piece: &ScreenPiece) -> &[Vec2] {
        &self.corners[piece.span.start as usize..piece.span.end as usize]
    }

    fn edges_of(&self, piece: &ScreenPiece) -> &[Vec3] {
        &self.edges[piece.span.start as usize..piece.span.end as usize]
    }

    /// Clip a convex world polygon to the view and keep what is left.
    pub(super) fn push(&mut self, view: &StageView, polygon: &[Vec3]) -> Projected {
        self.clipped.clear();
        self.clipped.extend(polygon.iter().map(|&p| view.clip(p)));
        for plane in [
            Vec4::new(0.0, 0.0, 1.0, 0.0),
            Vec4::new(1.0, 0.0, 0.0, VIEW_MARGIN),
            Vec4::new(-1.0, 0.0, 0.0, VIEW_MARGIN),
            Vec4::new(0.0, 1.0, 0.0, VIEW_MARGIN),
            Vec4::new(0.0, -1.0, 0.0, VIEW_MARGIN),
        ] {
            clip_polygon(
                &mut self.clipped,
                &mut self.clip_scratch,
                |p| plane.dot(p),
                |a, b, t| a.lerp(b, t),
            );
        }
        if self.clipped.len() < 3 {
            return Projected::Outside;
        }
        let start = self.corners.len();
        for p in &self.clipped {
            self.corners.push(p.truncate().truncate() / p.w);
        }
        let ring = &mut self.corners[start..];
        let area = doubled_area(ring);
        if area.is_nan() || area.abs() <= MIN_DOUBLED_AREA {
            self.corners.truncate(start);
            return Projected::EdgeOn;
        }
        if area < 0.0 {
            ring.reverse();
        }
        let (mut min, mut max) = (ring[0], ring[0]);
        for (i, &a) in ring.iter().enumerate() {
            min = min.min(a);
            max = max.max(a);
            let along = ring[(i + 1) % ring.len()] - a;
            let inward = along.perp().normalize_or_zero();
            self.edges.push(if inward == Vec2::ZERO {
                // Two corners in one place bound nothing.
                Vec3::new(0.0, 0.0, f32::MAX)
            } else {
                inward.extend(-inward.dot(a))
            });
        }
        self.pieces.push(ScreenPiece {
            span: start as u32..self.corners.len() as u32,
            min,
            max,
        });
        Projected::Shown
    }

    /// Whether two pieces share more than a touching edge.
    pub(super) fn overlap(&self, a: &ScreenPiece, b: &ScreenPiece) -> bool {
        a.min.x < b.max.x
            && b.min.x < a.max.x
            && a.min.y < b.max.y
            && b.min.y < a.max.y
            && !self.separated(a, b)
            && !self.separated(b, a)
    }

    /// Whether an edge line of `a` has all of `b` on its outer side.
    fn separated(&self, a: &ScreenPiece, b: &ScreenPiece) -> bool {
        let corners = self.corners_of(b);
        self.edges_of(a).iter().any(|edge| {
            corners
                .iter()
                .all(|&p| edge.truncate().dot(p) + edge.z <= TOUCH_TOLERANCE)
        })
    }

    /// Fill `region` with the screen polygon two pieces share.
    pub(super) fn shared_region(
        &self,
        a: &ScreenPiece,
        b: &ScreenPiece,
        region: &mut Vec<Vec2>,
        scratch: &mut Vec<Vec2>,
    ) {
        region.clear();
        region.extend_from_slice(self.corners_of(a));
        for edge in self.edges_of(b) {
            clip_polygon(
                region,
                scratch,
                |p| edge.truncate().dot(p) + edge.z,
                |a, b, t| a.lerp(b, t),
            );
        }
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.pieces.capacity()
            + self.corners.capacity()
            + self.edges.capacity()
            + self.clipped.capacity()
            + self.clip_scratch.capacity()
    }
}

/// Twice a ring's signed area, counter-clockwise positive.
pub(super) fn doubled_area(ring: &[Vec2]) -> f32 {
    let Some(&first) = ring.first() else {
        return 0.0;
    };
    (1..ring.len().saturating_sub(1))
        .map(|i| (ring[i] - first).perp_dot(ring[i + 1] - first))
        .sum()
}

/// Keep the part of convex `polygon` where `height` is not negative.
pub(super) fn clip_polygon<P: Copy>(
    polygon: &mut Vec<P>,
    scratch: &mut Vec<P>,
    height: impl Fn(P) -> f32,
    between: impl Fn(P, P, f32) -> P,
) {
    let Some(&last) = polygon.last() else {
        return;
    };
    scratch.clear();
    let mut from = (last, height(last));
    for &p in polygon.iter() {
        let to = (p, height(p));
        if (from.1 < 0.0) != (to.1 < 0.0) {
            scratch.push(between(from.0, to.0, from.1 / (from.1 - to.1)));
        }
        if to.1 >= 0.0 {
            scratch.push(p);
        }
        from = to;
    }
    std::mem::swap(polygon, scratch);
}
