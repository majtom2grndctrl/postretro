// Whether an agent can walk between two floors: the one test every join site uses.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::{DVec2, Vec2};

use super::faces::Surface;
use super::slope::SAME_SLOPE_DEG;
use super::walk_grid::{FloorSpan, NavCell, WalkGrid};
use super::{STEP_EPS, Triangle};

/// Slack on a triangle's edge when a crossing is clipped to it, so one running
/// along an edge two triangles share is on both.
const EDGE_EPS_M: f64 = 5.0e-5;

/// Two pieces of ground end and start at the same place when this close along a
/// crossing.
const MEET_EPS_M: f64 = 1.0e-3;

/// Slack on a riser found along a crossing. Its ends are clipped, so on a steep
/// face they read less exactly than a height sampled at a column centre.
const RISER_EPS_M: f64 = 2.0e-3;

/// Whether two floors `offset` apart come within `reach` of each other somewhere
/// between, each carried on along its own slope. Two points of one ramp always
/// do, however far apart. Across a ramp its slope predicts no rise, so there
/// only the real drop counts. Level floors compare heights.
///
/// This knows nothing of where each floor ends. [`WalkGrid::joined`] does.
pub(super) fn floors_meet(from: &FloorSpan, to: &FloorSpan, offset: Vec2, reach: f32) -> bool {
    let at_from = from.floor_y - (to.floor_y - to.slope.gradient.dot(offset));
    let at_to = from.floor_y + from.slope.gradient.dot(offset) - to.floor_y;
    at_from.abs() <= reach || at_to.abs() <= reach || (at_from < 0.0) != (at_to < 0.0)
}

impl WalkGrid {
    /// Whether an agent walks between two spans of neighbouring columns, either
    /// way, climbing no riser taller than `step`.
    ///
    /// Level spans compare heights, and spans of one face join along it. Around
    /// a ramp's edges the crossing is followed over the ground between the two
    /// centres, so a ramp joins its foot and lip at any cell size and heading,
    /// while a ledge at its head or a drop off its side stays cut however far
    /// the ramp climbs within a cell.
    pub(super) fn joined(&self, from: &NavCell, to: &NavCell, step: f32) -> bool {
        let (a, b) = (&from.floor, &to.floor);
        let reach = step + STEP_EPS;
        if a.slope.is_level() && b.slope.is_level() {
            return (a.floor_y - b.floor_y).abs() <= reach;
        }
        let (start, end) = (self.center(from.x, from.z), self.center(to.x, to.z));
        if a.slope.face == b.slope.face && floors_meet(a, b, end - start, reach) {
            return true;
        }
        let steepest = a.slope.recorded_deg.max(b.slope.recorded_deg);
        self.ground.crosses(
            [self.idx(from.x, from.z), self.idx(to.x, to.z)],
            (start.as_dvec2(), f64::from(a.floor_y)),
            (end.as_dvec2(), f64::from(b.floor_y)),
            steepest,
            f64::from(step) + RISER_EPS_M,
        )
    }

    /// Whether `cell` walks onto any span of the column `(dx, dz)` away.
    pub(super) fn joins_neighbor(&self, cell: &NavCell, dx: i32, dz: i32, step: f32) -> bool {
        let (Some(x), Some(z)) = (
            cell.x.checked_add_signed(dx).filter(|x| *x < self.dim_x),
            cell.z.checked_add_signed(dz).filter(|z| *z < self.dim_z),
        ) else {
            return false;
        };
        self.spans_at(x, z)
            .iter()
            .any(|&floor| self.joined(cell, &NavCell { x, z, floor }, step))
    }
}

/// The walkable triangles over every column that holds a sloped span or adjoins
/// one. Empty on a map with no slopes.
#[derive(Default)]
pub(super) struct SlopedGround {
    pieces: Vec<Piece>,
    /// `(column index, piece index)`, ascending.
    by_column: Vec<(usize, u32)>,
}

/// One walkable triangle, seen from above, with its height as a plane.
struct Piece {
    /// Each edge's start and unit inward normal.
    edges: [(DVec2, DVec2); 3],
    /// A point of the plane, its height, and the plane's rise per metre.
    corner: DVec2,
    corner_y: f64,
    gradient: DVec2,
    recorded_deg: f32,
}

impl Piece {
    fn new(triangle: &Triangle, gradient: Vec2, recorded_deg: f32) -> Option<Self> {
        let corners =
            [triangle.a, triangle.b, triangle.c].map(|v| DVec2::new(v.x.into(), v.z.into()));
        let winding = (corners[1] - corners[0]).perp_dot(corners[2] - corners[0]);
        if winding == 0.0 {
            return None;
        }
        let edges = [0, 1, 2].map(|side| {
            let start = corners[side];
            let along = corners[(side + 1) % 3] - start;
            (start, (along.perp() * winding.signum()).normalize_or_zero())
        });
        Some(Self {
            edges,
            corner: corners[0],
            corner_y: triangle.a.y.into(),
            gradient: gradient.as_dvec2(),
            recorded_deg,
        })
    }

    /// The part of the line from `start` along unit `heading` over this piece,
    /// within `0..=length`, or `None` when it misses.
    fn stretch(&self, start: DVec2, heading: DVec2, length: f64) -> Option<Stretch> {
        let (mut enter, mut leave) = (0.0_f64, length);
        for (corner, inward) in self.edges {
            let inside = (start - corner).dot(inward) + EDGE_EPS_M;
            let gain = heading.dot(inward);
            if gain.abs() <= f64::EPSILON {
                if inside < 0.0 {
                    return None;
                }
            } else if gain > 0.0 {
                enter = enter.max(-inside / gain);
            } else {
                leave = leave.min(-inside / gain);
            }
        }
        (enter <= leave).then(|| Stretch {
            enter,
            leave,
            start_y: self.corner_y + self.gradient.dot(start - self.corner),
            rise: self.gradient.dot(heading),
        })
    }
}

/// Ground under one part of a crossing: `enter..=leave` metres along it.
#[derive(Debug, Clone, Copy)]
struct Stretch {
    enter: f64,
    leave: f64,
    /// Height of this ground's plane where the crossing starts.
    start_y: f64,
    /// Rise per metre along the crossing.
    rise: f64,
}

impl Stretch {
    fn point(at: f64, y: f64) -> Self {
        Self {
            enter: at,
            leave: at,
            start_y: y,
            rise: 0.0,
        }
    }

    fn y(&self, at: f64) -> f64 {
        self.start_y + self.rise * at
    }

    fn covers(&self, at: f64) -> bool {
        self.enter - MEET_EPS_M <= at && at <= self.leave + MEET_EPS_M
    }

    fn within(&self, next: &Stretch, at: f64, riser: f64) -> bool {
        (self.y(at) - next.y(at)).abs() <= riser
    }

    /// Whether an agent going forward on this ground steps onto `next`, either
    /// where this ends or where `next` begins.
    fn steps_onto(&self, next: &Stretch, riser: f64) -> bool {
        (next.covers(self.leave) && self.within(next, self.leave, riser))
            || (self.covers(next.enter) && self.within(next, next.enter, riser))
    }

    /// Whether `next` starts past a gap in the ground ahead of this one, and the
    /// two rims are within a riser. Column centres never see a gap narrower than
    /// a cell on level ground either.
    fn clears_gap_onto(&self, next: &Stretch, riser: f64) -> bool {
        next.enter > self.leave + MEET_EPS_M
            && (self.y(self.leave) - next.y(next.enter)).abs() <= riser
    }
}

impl SlopedGround {
    /// Gather the ground around every sloped span of `grid`.
    pub(super) fn around_slopes(
        grid: &WalkGrid,
        triangles: &[Triangle],
        surfaces: &[Surface],
    ) -> Self {
        let mut near_slope = vec![false; grid.cells.len()];
        let mut any = false;
        for z in 0..grid.dim_z {
            for x in 0..grid.dim_x {
                if grid.spans_at(x, z).iter().all(|span| span.slope.is_level()) {
                    continue;
                }
                any = true;
                for (x, z) in [
                    (x, z),
                    (x.saturating_sub(1), z),
                    ((x + 1).min(grid.dim_x - 1), z),
                    (x, z.saturating_sub(1)),
                    (x, (z + 1).min(grid.dim_z - 1)),
                ] {
                    near_slope[grid.idx(x, z)] = true;
                }
            }
        }
        let mut ground = Self::default();
        if !any {
            return ground;
        }

        for (triangle, surface) in triangles.iter().zip(surfaces) {
            let Surface::Walkable(slope) = surface else {
                continue;
            };
            let Some(piece) = Piece::new(triangle, slope.gradient, slope.recorded_deg) else {
                continue;
            };
            let index = ground.pieces.len() as u32;
            let known = ground.by_column.len();
            let (columns_x, columns_z) = grid.columns_under(triangle);
            for z in columns_z {
                for x in columns_x.clone() {
                    let column = grid.idx(x, z);
                    if near_slope[column] {
                        ground.by_column.push((column, index));
                    }
                }
            }
            if ground.by_column.len() > known {
                ground.pieces.push(piece);
            }
        }
        ground.by_column.sort_unstable();
        ground
    }

    /// Whether the ground carries an agent from one column centre to the next
    /// with no riser past `riser`. Only ground no steeper than `steepest` counts:
    /// a steeper face too narrow for a cell of its own is in no region, so a
    /// route over it would hide a climb from the agents that cannot make it.
    fn crosses(
        &self,
        columns: [usize; 2],
        (start, start_y): (DVec2, f64),
        (end, end_y): (DVec2, f64),
        steepest: f32,
        riser: f64,
    ) -> bool {
        let length = start.distance(end);
        let heading = (end - start) / length;
        let mut pieces: Vec<u32> = columns
            .into_iter()
            .flat_map(|column| self.pieces_over(column))
            .collect();
        pieces.sort_unstable();
        pieces.dedup();

        // The agent starts and ends as ground of no length at each centre.
        let mut stretches = vec![Stretch::point(0.0, start_y)];
        stretches.extend(
            pieces
                .into_iter()
                .map(|piece| &self.pieces[piece as usize])
                .filter(|piece| piece.recorded_deg <= steepest + SAME_SLOPE_DEG)
                .filter_map(|piece| piece.stretch(start, heading, length)),
        );
        let goal = stretches.len();
        stretches.push(Stretch::point(length, end_y));

        // A gap in the ground is crossed only from a rim that leads nowhere else
        // to one that nothing else leads to, whichever way the agent goes.
        let gap_after = |here: &Stretch| {
            !stretches
                .iter()
                .any(|next| next.leave > here.leave + MEET_EPS_M && here.steps_onto(next, riser))
        };
        let gap_before = |here: &Stretch| {
            !stretches
                .iter()
                .any(|last| last.enter < here.enter - MEET_EPS_M && last.steps_onto(here, riser))
        };

        let mut reached = vec![false; stretches.len()];
        reached[0] = true;
        let mut pending = vec![0];
        while let Some(index) = pending.pop() {
            if index == goal {
                return true;
            }
            let here = stretches[index];
            for (other, next) in stretches.iter().enumerate() {
                if !reached[other]
                    && (here.steps_onto(next, riser)
                        || (here.clears_gap_onto(next, riser)
                            && gap_after(&here)
                            && gap_before(next)))
                {
                    reached[other] = true;
                    pending.push(other);
                }
            }
        }
        false
    }

    fn pieces_over(&self, column: usize) -> impl Iterator<Item = u32> + '_ {
        let first = self.by_column.partition_point(|entry| entry.0 < column);
        self.by_column[first..]
            .iter()
            .take_while(move |entry| entry.0 == column)
            .map(|entry| entry.1)
    }
}
