// The shape a strike reaches: an upright body line and a wedge about its yaw.
// Pure, and shared by the client's sweep, the host's sweep and its checks.
// See: context/lib/entity_model.md §Components (Weapon vocabulary)

use glam::{Vec2, Vec3};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::PlayerMovementComponent;
use postretro_render_data::cone_frustum::Aabb;

/// How far each side of the arc the host widens when it judges a declared
/// point, and how far outside that a point may still lie. The yaw it judges by
/// is the client's own, so this covers only the gap between where the client
/// predicted its pawn and where the host resolved it, which turns the bearing
/// most at close range.
pub const ARC_TOLERANCE_DEGREES: f32 = 5.0;
pub const ARC_POINT_SLACK: f32 = 0.25;

/// A wielder's body for a strike: the upright line from its feet to its eye.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyLine {
    pub feet: Vec3,
    pub eye: Vec3,
}

impl BodyLine {
    /// A player pawn's line, at its live pose.
    pub fn of_pawn(registry: &EntityRegistry, pawn: EntityId) -> Option<Self> {
        let center = registry.get_component::<Transform>(pawn).ok()?.position;
        let capsule = &registry
            .get_component::<PlayerMovementComponent>(pawn)
            .ok()?
            .capsule;
        Some(Self {
            feet: center - Vec3::Y * (capsule.half_height + capsule.radius),
            eye: center + Vec3::Y * capsule.eye_height,
        })
    }

    pub fn distance(&self, point: Vec3) -> f32 {
        let y = point.y.clamp(self.feet.y, self.eye.y.max(self.feet.y));
        Vec3::new(self.eye.x, y, self.eye.z).distance(point)
    }
}

/// Where a strike lands: within `reach` of the body, inside `arc_degrees`
/// about `yaw`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrikeShape {
    pub body: BodyLine,
    pub yaw: f32,
    pub arc_degrees: f32,
    pub reach: f32,
}

impl StrikeShape {
    /// The point of `volume` nearest the body that the arc covers, with its
    /// distance; `None` when no covered point is within reach.
    pub fn nearest_covered_point(&self, volume: Aabb) -> Option<(Vec3, f32)> {
        let axis = Vec2::new(self.body.eye.x, self.body.eye.z);
        let min = Vec2::new(volume.min.x, volume.min.z) - axis;
        let max = Vec2::new(volume.max.x, volume.max.z) - axis;
        if !min.is_finite() || !max.is_finite() || !self.yaw.is_finite() {
            return None;
        }
        let nearest = self
            .wedges()
            .into_iter()
            .flatten()
            .filter_map(|wedge| wedge.nearest_in_rect(min, max))
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?;
        // The height nearest the eye among those nearest the line: sight runs
        // from the eye, so a tall body is judged where it is most exposed.
        let top = self.body.eye.y.max(self.body.feet.y);
        let y = if volume.max.y < self.body.feet.y {
            volume.max.y
        } else {
            top.clamp(volume.min.y, volume.max.y)
        };
        let point = Vec3::new(axis.x + nearest.x, y, axis.y + nearest.y);
        let distance = self.body.distance(point);
        (distance <= self.reach).then_some((point, distance))
    }

    /// Whether the arc covers `point`, widened by the host's tolerance.
    pub fn arc_admits(&self, point: Vec3) -> bool {
        let offset = Vec2::new(point.x - self.body.eye.x, point.z - self.body.eye.z);
        if !offset.is_finite() || !self.yaw.is_finite() {
            return false;
        }
        let half = (self.arc_degrees * 0.5 + ARC_TOLERANCE_DEGREES).to_radians();
        let forward = forward(self.yaw);
        if half >= std::f32::consts::PI || forward.angle_to(offset).abs() <= half {
            return true;
        }
        [half, -half].into_iter().any(|angle| {
            let edge = Vec2::from_angle(angle).rotate(forward);
            let along = edge * offset.dot(edge).max(0.0);
            offset.distance(along) <= ARC_POINT_SLACK
        })
    }

    /// The arc as convex wedges: one, or two halves past a half circle.
    fn wedges(&self) -> [Option<Wedge>; 2] {
        let forward = forward(self.yaw);
        let arc = self.arc_degrees.to_radians();
        if arc <= std::f32::consts::PI {
            return [Some(Wedge::new(forward, arc * 0.5)), None];
        }
        let quarter = arc * 0.25;
        [quarter, -quarter]
            .map(|turn| Some(Wedge::new(Vec2::from_angle(turn).rotate(forward), quarter)))
    }
}

/// `(x, z)` a pawn at `yaw` faces.
fn forward(yaw: f32) -> Vec2 {
    Vec2::new(-yaw.sin(), -yaw.cos())
}

/// At most a half circle about its forward, from the origin: the overlap of the
/// two half-planes its edges bound.
#[derive(Debug, Clone, Copy)]
struct Wedge {
    /// Inward normals of the two edges.
    normals: [Vec2; 2],
}

/// A rectangle cut by two lines has at most six corners.
type Corners = [Vec2; 6];

impl Wedge {
    fn new(forward: Vec2, half_angle: f32) -> Self {
        let edge = |angle: f32| Vec2::from_angle(angle).rotate(forward);
        Self {
            normals: [-edge(half_angle).perp(), edge(-half_angle).perp()],
        }
    }

    /// The point of the rectangle inside the wedge nearest the origin.
    fn nearest_in_rect(&self, min: Vec2, max: Vec2) -> Option<Vec2> {
        let mut corners: Corners = [Vec2::ZERO; 6];
        corners[..4].copy_from_slice(&[min, Vec2::new(max.x, min.y), max, Vec2::new(min.x, max.y)]);
        let mut count = 4;
        for normal in self.normals {
            (corners, count) = clip(&corners[..count], normal);
        }
        let shape = &corners[..count];
        if shape.is_empty() {
            return None;
        }
        // The wedge's tip is the origin, so a body around it is touched there.
        if min.cmple(Vec2::ZERO).all() && max.cmpge(Vec2::ZERO).all() {
            return Some(Vec2::ZERO);
        }
        (0..count)
            .map(|index| nearest_on_segment(shape[index], shape[(index + 1) % count]))
            .min_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
    }
}

/// The part of a convex polygon where `dot(normal, point) >= 0`.
fn clip(shape: &[Vec2], normal: Vec2) -> (Corners, usize) {
    let mut kept: Corners = [Vec2::ZERO; 6];
    let mut count = 0;
    let mut keep = |point| {
        // Rounding on a sliver could repeat a corner; never past the bound.
        if count < kept.len() {
            kept[count] = point;
            count += 1;
        }
    };
    for (index, &corner) in shape.iter().enumerate() {
        let next = shape[(index + 1) % shape.len()];
        let (here, there) = (normal.dot(corner), normal.dot(next));
        if here >= 0.0 {
            keep(corner);
        }
        if (here > 0.0 && there < 0.0) || (here < 0.0 && there > 0.0) {
            keep(corner.lerp(next, here / (here - there)));
        }
    }
    (kept, count)
}

fn nearest_on_segment(a: Vec2, b: Vec2) -> Vec2 {
    let along = b - a;
    let length_squared = along.length_squared();
    if length_squared <= f32::EPSILON {
        return a;
    }
    a + along * (-a.dot(along) / length_squared).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(arc_degrees: f32, reach: f32) -> StrikeShape {
        StrikeShape {
            body: BodyLine {
                feet: Vec3::ZERO,
                eye: Vec3::Y * 1.6,
            },
            yaw: 0.0,
            arc_degrees,
            reach,
        }
    }

    fn cube(center: Vec3, half: f32) -> Aabb {
        Aabb {
            min: center - Vec3::splat(half),
            max: center + Vec3::splat(half),
        }
    }

    fn near(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1.0e-4,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn a_body_ahead_is_covered_and_one_behind_or_past_reach_is_not() {
        let swing = shape(90.0, 2.0);
        let (point, distance) = swing
            .nearest_covered_point(cube(Vec3::new(0.0, 1.0, -2.0), 0.5))
            .unwrap();
        near(distance, 1.5);
        near(point.z, -1.5);
        assert!(
            swing
                .nearest_covered_point(cube(Vec3::new(0.0, 1.0, 2.0), 0.5))
                .is_none()
        );
        assert!(
            swing
                .nearest_covered_point(cube(Vec3::new(0.0, 1.0, -2.6), 0.5))
                .is_none()
        );
    }

    #[test]
    fn a_body_straddling_the_arc_is_judged_by_the_part_inside() {
        // Wholly past a 60 degree arc's edge, but its near corner is inside a
        // 90 degree one, farther away than the body's own nearest point.
        let body = cube(Vec3::new(1.5, 1.0, -1.0), 0.4);
        assert!(shape(60.0, 5.0).nearest_covered_point(body).is_none());
        let (point, distance) = shape(90.0, 5.0).nearest_covered_point(body).unwrap();
        near(point.x, -point.z);
        near(distance, (1.1_f32 * 1.1 * 2.0).sqrt());
    }

    #[test]
    fn an_arc_past_a_half_circle_covers_both_sides_but_not_the_gap() {
        let swing = shape(270.0, 3.0);
        for side in [-1.0, 1.0] {
            let beside = cube(Vec3::new(side * 2.0, 1.0, 0.8), 0.3);
            assert!(swing.nearest_covered_point(beside).is_some());
        }
        let behind = cube(Vec3::new(0.0, 1.0, 2.0), 0.3);
        assert!(swing.nearest_covered_point(behind).is_none());
        assert!(shape(360.0, 3.0).nearest_covered_point(behind).is_some());
    }

    #[test]
    fn height_counts_from_the_upright_body_line() {
        let swing = shape(90.0, 2.0);
        // Level with the shins, and a floor up.
        assert!(
            swing
                .nearest_covered_point(cube(Vec3::new(0.0, -0.5, -1.5), 0.5))
                .is_some()
        );
        assert!(
            swing
                .nearest_covered_point(cube(Vec3::new(0.0, 4.5, -1.0), 0.5))
                .is_none()
        );
        near(swing.body.distance(Vec3::new(0.0, 0.3, -1.0)), 1.0);
        near(swing.body.distance(Vec3::new(0.0, 2.6, 0.0)), 1.0);
    }

    #[test]
    fn a_body_around_the_wielder_is_touched_at_no_distance() {
        let (_, distance) = shape(30.0, 2.0)
            .nearest_covered_point(cube(Vec3::new(0.0, 1.0, 0.3), 0.5))
            .unwrap();
        near(distance, 0.0);
    }

    #[test]
    fn the_host_admits_a_point_just_outside_the_arc() {
        let swing = shape(90.0, 2.0);
        let at = |degrees: f32, distance: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            swing.arc_admits(Vec3::new(sin, 1.0, -cos) * Vec3::new(distance, 1.0, distance))
        };
        assert!(at(49.0, 50.0) && at(-49.0, 50.0), "five degrees a side");
        assert!(!at(56.0, 50.0) && !at(-56.0, 50.0));
        assert!(at(60.0, 1.0), "a quarter metre up close");
        assert!(!at(75.0, 1.0) && !at(180.0, 1.0));
    }
}
