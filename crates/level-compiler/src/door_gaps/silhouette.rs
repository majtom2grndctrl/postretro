// Silhouettes: a mover and the solids around it seen along one axis, as
// convex outlines in the plane across it, and the sight lines no outline
// covers.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 5)

use std::ops::ControlFlow;

use glam::DVec2;

/// Half the width of the widest slit read as closed: 1e-5 m, the tolerance
/// door sealing puts on a portal corner beside a door's plane, for the same
/// reason. Each outline grows by it.
const HALF_NOISE_M: f64 = 5.0e-6;

/// Two coordinates this close are one; far below any noise the outlines
/// already absorb.
const SAME_COORDINATE_M: f64 = 1.0e-9;

/// An edge that strays less than this off an axis over its length runs along
/// it, as every edge of an upright brush does but for parse noise.
const AXIS_ALIGNED_M: f64 = 1.0e-6;

/// Whose solid an outline is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Owner {
    /// The mover being judged.
    Mover,
    /// Static solid, or another mover.
    Bound,
}

/// A rectangle of the plane.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rect {
    pub(super) min: DVec2,
    pub(super) max: DVec2,
}

impl Rect {
    pub(super) fn around(points: impl IntoIterator<Item = DVec2>) -> Self {
        let empty = Self {
            min: DVec2::INFINITY,
            max: DVec2::NEG_INFINITY,
        };
        points.into_iter().fold(empty, |rect, p| Self {
            min: rect.min.min(p),
            max: rect.max.max(p),
        })
    }

    pub(super) fn grown(self, by: f64) -> Self {
        Self {
            min: self.min - by,
            max: self.max + by,
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.min.cmplt(other.max).all() && other.min.cmplt(self.max).all()
    }
}

/// Where a line along an axis lies inside an outline.
struct Span {
    low: f64,
    high: f64,
    /// The outward normals of the edges it enters and leaves through.
    normals: [DVec2; 2],
}

/// One convex solid's outline.
#[derive(Debug, Clone)]
pub(super) struct Outline {
    pub(super) owner: Owner,
    corners: Vec<DVec2>,
    /// Outward half-planes `normal · p <= distance`, one per edge.
    sides: Vec<(DVec2, f64)>,
    bounds: Rect,
}

impl Outline {
    /// The outline around counter-clockwise convex `corners`; `None` when
    /// they span no area.
    pub(super) fn new(owner: Owner, corners: Vec<DVec2>) -> Option<Self> {
        if corners.len() < 3 {
            return None;
        }
        let sides = edges(&corners)
            .map(|(a, b)| {
                let normal = -(b - a).perp().normalize_or_zero();
                (normal, normal.dot(a))
            })
            .collect();
        Some(Self {
            owner,
            sides,
            bounds: Rect::around(corners.iter().copied()),
            corners,
        })
    }

    pub(super) fn meets(&self, rect: &Rect) -> bool {
        self.bounds.overlaps(rect)
    }

    /// Where the line running along `axis` at `at` on the other axis lies
    /// inside the outline grown by [`HALF_NOISE_M`]. The grown bounds cut the
    /// spike a sharp corner's grown sides would meet in.
    fn span(&self, axis: usize, at: f64) -> Option<Span> {
        let across = 1 - axis;
        let grown = self.bounds.grown(HALF_NOISE_M);
        if at < grown.min[across] || at > grown.max[across] {
            return None;
        }
        let unit = DVec2::AXES[axis];
        let mut span = Span {
            low: grown.min[axis],
            high: grown.max[axis],
            normals: [-unit, unit],
        };
        for &(normal, distance) in &self.sides {
            let slack = distance + HALF_NOISE_M - normal[across] * at;
            if normal[axis].abs() < 1.0e-12 {
                if slack < 0.0 {
                    return None;
                }
                continue;
            }
            let at = slack / normal[axis];
            if normal[axis] > 0.0 && at < span.high {
                (span.high, span.normals[1]) = (at, normal);
            } else if normal[axis] < 0.0 && at > span.low {
                (span.low, span.normals[0]) = (at, normal);
            }
        }
        (span.low < span.high).then_some(span)
    }
}

/// What a sight line's crossing ends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    Solid(Owner),
    /// Nothing among the outlines given.
    Open,
}

/// The uncovered stretch through a point along one axis.
#[derive(Debug, Clone, Copy)]
pub(super) struct Crossing {
    pub(super) ends: [End; 2],
    pub(super) low: f64,
    pub(super) high: f64,
    axis: usize,
    /// The outward normals of the edges it ends on, along the axis where it
    /// is open.
    normals: [DVec2; 2],
}

impl Crossing {
    /// The stretch along its axis.
    pub(super) fn length(&self) -> f64 {
        self.high - self.low
    }

    /// The width of the gap it crosses the middle of, as authored, before
    /// the outlines grew, at the wider end of the gap's `run` along the other
    /// axis: from where it ends on one edge square to the other edge,
    /// whichever way is shorter. A slanted gap is then as wide as an upright
    /// one, and a wedge as wide as its mouth.
    pub(super) fn width(&self, run: f64) -> f64 {
        let [low, high] = self.normals;
        let across = 1 - self.axis;
        let taper = low[across] / low[self.axis] - high[across] / high[self.axis];
        let longest = self.length() + taper.abs() * run * 0.5;
        longest * low[self.axis].abs().min(high[self.axis].abs()) + 2.0 * HALF_NOISE_M
    }
}

/// The stretch through uncovered `point` along `axis`. Where the mover's
/// edge and another solid's end it together, it ends on the mover: moving
/// that edge closes it.
pub(super) fn crossing(outlines: &[Outline], point: DVec2, axis: usize) -> Crossing {
    let mut crossing = Crossing {
        ends: [End::Open; 2],
        low: f64::NEG_INFINITY,
        high: f64::INFINITY,
        axis,
        normals: [DVec2::AXES[axis]; 2],
    };
    // The mover last, so its ties hold whatever order the outlines come in.
    let of = |owner| outlines.iter().filter(move |o| o.owner == owner);
    for outline in of(Owner::Bound).chain(of(Owner::Mover)) {
        let Some(span) = outline.span(axis, point[1 - axis]) else {
            continue;
        };
        let end = End::Solid(outline.owner);
        let tie = match outline.owner {
            Owner::Mover => 2.0 * HALF_NOISE_M,
            Owner::Bound => 0.0,
        };
        if span.high <= point[axis] {
            if span.high > crossing.low - tie {
                (crossing.ends[0], crossing.normals[0]) = (end, span.normals[1]);
            }
            crossing.low = crossing.low.max(span.high);
        } else if span.low >= point[axis] {
            if span.low < crossing.high + tie {
                (crossing.ends[1], crossing.normals[1]) = (end, span.normals[0]);
            }
            crossing.high = crossing.high.min(span.low);
        }
    }
    crossing
}

/// An uncovered point, and the size of the uncovered patch it stands in the
/// middle of.
#[derive(Debug, Clone, Copy)]
pub(super) struct Uncovered {
    pub(super) at: DVec2,
    pub(super) size: DVec2,
}

/// Visit one point in every uncovered patch of `rect`. The patches are cut
/// at each outline corner and each crossing of two outlines' edges, so what
/// ends the crossings through a patch is the same all over it, and none is
/// missed however thin.
pub(super) fn visit_uncovered<B>(
    outlines: &[Outline],
    rect: Rect,
    mut visit: impl FnMut(Uncovered) -> ControlFlow<B>,
) -> ControlFlow<B> {
    let stops = [0, 1].map(|axis| stops(outlines, rect, axis));
    for row in stops[1].windows(2) {
        let v = (row[0] + row[1]) * 0.5;
        let mut covered: Vec<(f64, f64)> = outlines
            .iter()
            .filter_map(|o| o.span(0, v))
            .map(|span| (span.low, span.high))
            .collect();
        covered.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The open stretches of this row, each cut at the stops inside it.
        let mut from = rect.min.x;
        for (low, high) in covered.into_iter().chain([(rect.max.x, rect.max.x)]) {
            let to = low.min(rect.max.x);
            if to - from > SAME_COORDINATE_M {
                let inside = stops[0].iter().copied().filter(|&u| u > from && u < to);
                let mut start = from;
                for end in inside.chain([to]) {
                    if end - start > SAME_COORDINATE_M {
                        visit(Uncovered {
                            at: DVec2::new((start + end) * 0.5, v),
                            size: DVec2::new(end - start, row[1] - row[0]),
                        })?;
                    }
                    start = end;
                }
            }
            from = from.max(high);
        }
    }
    ControlFlow::Continue(())
}

/// The coordinates along `axis` at which what covers `rect` can change.
fn stops(outlines: &[Outline], rect: Rect, axis: usize) -> Vec<f64> {
    let mut stops = vec![rect.min[axis], rect.max[axis]];
    stops.extend(
        outlines
            .iter()
            .flat_map(|o| o.corners.iter().map(|c| c[axis])),
    );
    // Two edges along the axes cross at coordinates their corners already
    // give; only a sloped edge adds one.
    let sloped = outlines
        .iter()
        .flat_map(|o| edges(&o.corners))
        .filter(|(a, b)| (*b - *a).abs().min_element() > AXIS_ALIGNED_M);
    for (a, b) in sloped {
        for (c, d) in outlines.iter().flat_map(|o| edges(&o.corners)) {
            let (along, other) = (b - a, d - c);
            let turn = along.perp_dot(other);
            if turn.abs() < 1.0e-12 {
                continue;
            }
            let t = (c - a).perp_dot(other) / turn;
            let s = (c - a).perp_dot(along) / turn;
            if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&s) {
                stops.push((a + along * t)[axis]);
            }
        }
    }
    stops.retain(|&at| at >= rect.min[axis] && at <= rect.max[axis]);
    stops.sort_by(f64::total_cmp);
    stops.dedup_by(|a, b| *a - *b <= SAME_COORDINATE_M);
    stops
}

fn edges(corners: &[DVec2]) -> impl Iterator<Item = (DVec2, DVec2)> + '_ {
    corners
        .iter()
        .copied()
        .zip(corners.iter().copied().cycle().skip(1))
}
