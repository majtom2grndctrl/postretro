// An eye by the surface as one level's fluids give way to the next one's.
// See: context/lib/entity_model.md §7e (What a swap keeps)

use glam::Vec3;
use postretro_collision::{
    ConvexLeaf, EnvironmentView, EnvironmentVolume, EnvironmentVolumes, LeafPlane,
};

use super::eye::{EYE_FLUID_MARGIN, FluidEye, FluidLook};

const SURFACE_Y: f32 = 2.0;
const TICK: f32 = 1.0 / 60.0;
const WATER: FluidLook = FluidLook {
    tint: [0.1, 0.3, 0.4, 0.5],
    muffle: 0.8,
};

fn pool(min_x: f32, surface_y: f32) -> EnvironmentVolume {
    let (min, max) = (
        Vec3::new(min_x, -10.0, -5.0),
        Vec3::new(min_x + 10.0, surface_y, 5.0),
    );
    let planes = [Vec3::X, Vec3::Y, Vec3::Z].into_iter().flat_map(|normal| {
        let (above, below) = (normal.dot(max), -normal.dot(min));
        [(normal, above), (-normal, below)].map(|(normal, distance)| LeafPlane { normal, distance })
    });
    EnvironmentVolume {
        source_entity: 1,
        priority: 0,
        gravity: None,
        push: None,
        force: 1.0,
        fluid: Some(0),
        brushes: vec![ConvexLeaf {
            planes: planes.collect(),
            aabb_min: min,
            aabb_max: max,
        }],
    }
}

fn update(eye: &mut FluidEye, volumes: &EnvironmentVolumes, at: Vec3) {
    let view = EnvironmentView::new(-9.81, volumes, &[]);
    eye.update(view, at, TICK, |_| Some(WATER));
}

/// An eye that dived and came up to just over the surface: the band still counts it
/// as in the water.
fn risen_into_the_band(volumes: &EnvironmentVolumes, at: Vec3) -> FluidEye {
    let mut eye = FluidEye::default();
    for _ in 0..30 {
        update(&mut eye, volumes, at - Vec3::Y);
    }
    update(&mut eye, volumes, at);
    assert_eq!(eye.tint(), WATER.tint);
    eye
}

// The surface lines up across a seam, and the pool's number does not.
#[test]
fn an_eye_in_the_band_over_the_surface_stays_as_it_was_past_a_seam() {
    let at = Vec3::new(25.0, SURFACE_Y + 0.5 * EYE_FLUID_MARGIN, 0.0);
    let here = EnvironmentVolumes::build(vec![pool(20.0, SURFACE_Y)]);
    let there = EnvironmentVolumes::build(vec![pool(-40.0, SURFACE_Y), pool(20.0, SURFACE_Y)]);

    let mut wet = risen_into_the_band(&here, at);
    wet.pass_seam();
    for _ in 0..30 {
        update(&mut wet, &there, at);
        assert_eq!((wet.tint(), wet.active_volume()), (WATER.tint, Some(1)));
    }

    let mut dry = FluidEye::default();
    update(&mut dry, &here, at);
    dry.pass_seam();
    update(&mut dry, &there, at);
    assert_eq!((dry.tint(), dry.active_volume()), ([0.0; 4], None));
}

#[test]
fn an_eye_past_the_band_of_every_pool_is_out_of_the_water() {
    let at = Vec3::new(25.0, SURFACE_Y + 0.5 * EYE_FLUID_MARGIN, 0.0);
    let here = EnvironmentVolumes::build(vec![pool(20.0, SURFACE_Y)]);
    for there in [
        EnvironmentVolumes::empty(),
        EnvironmentVolumes::build(vec![pool(20.0, SURFACE_Y - 0.5)]),
        EnvironmentVolumes::build(vec![pool(-40.0, SURFACE_Y)]),
    ] {
        let mut eye = risen_into_the_band(&here, at);
        eye.pass_seam();
        let mut last = eye.tint()[3];
        for _ in 0..3 {
            update(&mut eye, &there, at);
            assert_eq!(eye.active_volume(), None);
            let strength = eye.tint()[3];
            assert!(strength < last && strength > 0.0, "it eases out");
            last = strength;
        }
    }
}
