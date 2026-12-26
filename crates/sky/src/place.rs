// Where a sky's bearings point, how its wind crosses a horizon layer, and how far its faces may reach.
// See: context/lib/resource_management.md §4.9

use postretro_level_format::sky::{SkyLayerKind, SkyRecord};

use crate::warning::{Fault, SkyWarning};

/// The widest `arc` that drifts: a full ring would run against the wind behind
/// the player.
pub const WIDEST_DRIFTING_ARC: f32 = 180.0;
/// Parallax stops here: a share of a horizon layer's distance, or of an
/// overhead sheet's, from the anchor.
pub const PARALLAX_REACH: f32 = 0.5;

/// The way a bearing points: TrenchBroom's `angle`, counter-clockwise from
/// above, as entity yaw converts it. Bearing 0 is -Z.
pub fn bearing(degrees: f32) -> [f32; 3] {
    let (sin, cos) = sin_cos(degrees);
    [-sin as f32, 0.0, -cos as f32]
}

fn sin_cos(degrees: f32) -> (f64, f64) {
    libm::sincos(f64::from(degrees).to_radians())
}

/// The share of a wind blowing toward `wind` that crosses the centre of a layer
/// facing `facing`, positive toward the image's right. Exactly 0 where the wind
/// blows straight along the facing, to within what an `f32` bearing can hold.
pub fn across(wind: f32, facing: f32) -> f32 {
    let turn = (f64::from(facing) - f64::from(wind)).rem_euclid(360.0);
    let share = libm::sin(turn.to_radians());
    if share.abs() < 1.0e-6 {
        return 0.0;
    }
    share as f32
}

/// A horizon layer's speed as its image scrolls: signed, metres a second
/// across its centre, 0 for one too wide to drift.
pub fn horizon_scroll(speed: f32, wind: f32, facing: f32, arc: f32) -> f32 {
    if arc > WIDEST_DRIFTING_ARC {
        return 0.0;
    }
    // Adding 0 stores `-0` as 0.
    speed * across(wind, facing) + 0.0
}

/// How far from the anchor `point` is, as a layer's parallax counts it, and how
/// far it may be before that parallax stops. `None` for a layer with none.
fn reach(kind: SkyLayerKind, point: [f32; 3]) -> Option<[f32; 2]> {
    match kind {
        SkyLayerKind::Overhead {
            height,
            tilt,
            facing,
            ..
        } => {
            let toward = bearing(facing);
            let (sin, cos) = sin_cos(tilt);
            let (sin, cos) = (sin as f32, cos as f32);
            let near = (toward[0] * point[0] + toward[2] * point[2]) * sin + point[1] * cos;
            Some([near, height * cos * PARALLAX_REACH])
        }
        SkyLayerKind::Horizon { distance, .. } => {
            let [x, y, z] = point;
            let far = (x * x + y * y + z * z).sqrt();
            Some([far, distance? * PARALLAX_REACH])
        }
    }
}

/// Warns for each of `sky`'s layers whose parallax stops short of the faces
/// that wear the sky. `corners` are those faces' vertices in engine metres, and
/// `labels` name the layers.
pub fn reach_warnings(sky: &SkyRecord, labels: &[String], corners: &[[f32; 3]]) -> Vec<SkyWarning> {
    let from_anchor = |corner: &[f32; 3]| [0, 1, 2].map(|axis| corner[axis] - sky.anchor[axis]);
    let past = |(layer, label): (&postretro_level_format::sky::SkyLayer, &String)| {
        let [far, limit] = corners
            .iter()
            .filter_map(|corner| reach(layer.kind, from_anchor(corner)))
            .max_by(|a, b| a[0].total_cmp(&b[0]))?;
        if far <= limit {
            return None;
        }
        let field = match layer.kind {
            SkyLayerKind::Overhead { .. } => "height",
            SkyLayerKind::Horizon { .. } => "distance",
        };
        let fault = Fault::at(
            field,
            format!(
                "faces that wear the sky reach {far:.1} m from its centre, and the layer stops \
                 shifting at {limit:.1} m"
            ),
        );
        Some(fault.warn(&sky.name, Some(label), "past that it moves with the player"))
    };
    sky.layers.iter().zip(labels).filter_map(past).collect()
}

#[cfg(test)]
#[path = "place_tests.rs"]
mod tests;
