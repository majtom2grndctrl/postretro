// Where a sky's directions, sheets and order maps lie in the engine's space.
// See: context/lib/rendering_pipeline.md §7.3b · context/lib/resource_management.md §4.9

use glam::{Vec2, Vec3};

/// The way a bearing points: TrenchBroom's `angle`, counter-clockwise from
/// above, as entity yaw converts it. Bearing 0 is -Z.
pub fn bearing(degrees: f32) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Vec3::new(-sin, 0.0, -cos)
}

/// The right hand of someone facing `degrees`.
pub fn right_of(degrees: f32) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Vec3::new(cos, 0.0, -sin)
}

/// The way a light with `light_sun`'s pitch and yaw travels.
pub fn light_travel(angles: Vec3) -> Vec3 {
    let (pitch_sin, pitch_cos) = angles.x.to_radians().sin_cos();
    bearing(angles.y) * pitch_cos + Vec3::Y * pitch_sin
}

/// An overhead layer's flat sheet: its axes, its normal, and how far it is from
/// the anchor along that normal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sheet {
    /// Image right and image down for an image whose top points along bearing 0.
    pub right: Vec3,
    pub down: Vec3,
    /// Away from the ground.
    pub normal: Vec3,
    pub distance: f32,
    /// Straight above the anchor, where a leaning sheet pivots.
    pub pivot: Vec3,
}

impl Sheet {
    pub fn new(height: f32, tilt: f32, facing: f32) -> Self {
        let toward = bearing(facing);
        let (sin, cos) = tilt.to_radians().sin_cos();
        // Turning about the level axis leaves what lies across `toward` alone.
        let turned = |level: Vec3| {
            let along = level.dot(toward);
            level + (toward * (cos - 1.0) - Vec3::Y * sin) * along
        };
        Self {
            right: turned(right_of(0.0)),
            down: turned(-bearing(0.0)),
            normal: toward * sin + Vec3::Y * cos,
            distance: height * cos,
            pivot: Vec3::Y * height,
        }
    }
}

/// A ground-plan direction in a sheet's own right and down.
pub fn on_plan(direction: Vec3) -> Vec2 {
    Vec2::new(direction.dot(right_of(0.0)), direction.dot(-bearing(0.0)))
}

/// How an overhead order map lies on its sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapPlace {
    /// The map's right and down in the sheet's right and down.
    pub right: Vec2,
    pub down: Vec2,
    /// Metres one map texel covers.
    pub texel: f32,
    /// The map's middle in its own texels.
    pub middle: Vec2,
}

impl MapPlace {
    pub fn new(facing: f32, span: f32, size: [u32; 2]) -> Self {
        Self {
            right: on_plan(right_of(facing)),
            down: on_plan(-bearing(facing)),
            texel: span / size[0] as f32,
            middle: Vec2::new(size[0] as f32, size[1] as f32) * 0.5,
        }
    }

    /// Metres on the sheet from its pivot, for a place on the map.
    pub fn on_sheet(&self, map: Vec2) -> Vec2 {
        let from_middle = (map - self.middle) * self.texel;
        self.right * from_middle.x + self.down * from_middle.y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(a: Vec3, b: Vec3) {
        assert!((a - b).length() < 1.0e-5, "{a} is not {b}");
    }

    #[test]
    fn a_bearing_turns_counter_clockwise_from_above() {
        assert_close(bearing(0.0), Vec3::NEG_Z);
        assert_close(bearing(90.0), Vec3::NEG_X);
        assert_close(right_of(0.0), Vec3::X);
        assert_close(right_of(90.0), Vec3::NEG_Z);
    }

    #[test]
    fn a_light_pitched_down_travels_down_along_its_yaw() {
        let travel = light_travel(Vec3::new(-40.0, 200.0, 0.0));
        assert_close(travel, Vec3::new(0.262_003, -0.642_788, 0.719_846));
    }

    #[test]
    fn an_untilted_sheet_ignores_its_facing() {
        for facing in [0.0, 71.0, 200.0] {
            let sheet = Sheet::new(300.0, 0.0, facing);
            assert_close(sheet.right, Vec3::X);
            assert_close(sheet.down, Vec3::Z);
            assert_close(sheet.normal, Vec3::Y);
            assert!((sheet.distance - 300.0).abs() < 1.0e-3);
        }
    }

    // The brief: the low side is the one it faces, and it pivots overhead.
    #[test]
    fn a_tilted_sheet_comes_down_toward_its_facing_about_its_pivot() {
        for facing in [0.0, 135.0, 260.0] {
            let sheet = Sheet::new(300.0, 30.0, facing);
            assert!((sheet.normal.dot(sheet.pivot) - sheet.distance).abs() < 1.0e-3);
            // Down the slope, square to the normal and to the level axis.
            let slope = right_of(facing).cross(sheet.normal);
            let slope = slope * slope.dot(bearing(facing)).signum();
            assert!(slope.y < 0.0, "facing {facing}");
            assert!(sheet.right.dot(sheet.normal).abs() < 1.0e-5);
            assert!(sheet.down.dot(sheet.normal).abs() < 1.0e-5);
            assert!((sheet.right.length() - 1.0).abs() < 1.0e-5);
            assert!(sheet.right.dot(sheet.down).abs() < 1.0e-5);
        }
    }

    #[test]
    fn an_order_map_turns_its_top_toward_its_facing() {
        let place = MapPlace::new(90.0, 4000.0, [128, 128]);
        let top = place.on_sheet(Vec2::new(64.0, 0.0));
        // Bearing 90 is -X, a sheet's left.
        assert!((top - Vec2::new(-2000.0, 0.0)).length() < 1.0e-2, "{top}");
    }
}
