// Where an effect comes from: its point, its ways and the area it fills.
// See: context/lib/entity_model.md §8.

use glam::{Quat, Vec3};
use postretro_foundation::{ParticleDirection, SpawnArea};

/// What an effect leaves from at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectSource {
    pub point: Vec3,
    /// The way out: a surface's normal, the top of an emitter's entity, the
    /// back of a projectile in flight. Zero means up.
    pub normal: Vec3,
    /// The shot's direction, where one was fired.
    pub shot: Option<Vec3>,
    /// Turns an authored direction and a box: an emitter's entity's rotation,
    /// and none for a trail or a throw.
    pub axes: Quat,
    /// Metres per second, of which a layer may pass on a share.
    pub velocity: Vec3,
}

impl EffectSource {
    /// The unit middle of the cone a layer's particles leave in.
    pub(super) fn way(&self, direction: ParticleDirection) -> Vec3 {
        let normal = self.normal.normalize_or(Vec3::Y);
        let shot = self.shot.and_then(Vec3::try_normalize);
        match direction {
            ParticleDirection::Normal => normal,
            ParticleDirection::Up => Vec3::Y,
            ParticleDirection::Shot => shot.unwrap_or(normal),
            ParticleDirection::Reflect => {
                shot.map_or(normal, |shot| shot - normal * (2.0 * shot.dot(normal)))
            }
            ParticleDirection::Along(way) => {
                let way = Vec3::from(way);
                // Scaled first, so no finite length is too long or too short.
                let way = way / way.abs().max_element();
                (self.axes * way).normalize_or(normal)
            }
        }
    }

    /// Where one particle starts, `draws` filling the area evenly.
    ///
    /// The one place a start is chosen: keeping it before a struck surface and
    /// short of a wall belongs here.
    pub(super) fn start(&self, area: Option<SpawnArea>, draws: [f32; 3]) -> Vec3 {
        let offset = match area {
            None => Vec3::ZERO,
            Some(SpawnArea::Sphere(radius)) => {
                let [height, around, out] = draws;
                let y = 1.0 - 2.0 * height;
                let ring = (1.0 - y * y).max(0.0).sqrt();
                let (sin, cos) = (around * std::f32::consts::TAU).sin_cos();
                // Volume grows with the cube of the radius.
                Vec3::new(ring * cos, y, ring * sin) * (radius * out.cbrt())
            }
            Some(SpawnArea::Box(sides)) => {
                self.axes * ((Vec3::from(draws) - 0.5) * Vec3::from(sides))
            }
        };
        self.point + offset
    }
}

/// A source across one step.
#[derive(Clone, Copy)]
pub(super) struct SourceMotion {
    from: EffectSource,
    to: EffectSource,
    moves: bool,
}

impl SourceMotion {
    pub(super) fn new(from: EffectSource, to: EffectSource) -> Self {
        Self {
            from,
            to,
            moves: from != to,
        }
    }

    pub(super) fn still(source: EffectSource) -> Self {
        Self::new(source, source)
    }

    /// The source `share` of the way through the step.
    pub(super) fn at(&self, share: f32) -> EffectSource {
        let Self { from, to, moves } = self;
        if !moves {
            return *to;
        }
        EffectSource {
            point: from.point.lerp(to.point, share),
            normal: from.normal.lerp(to.normal, share).normalize_or(to.normal),
            shot: to.shot,
            axes: from.axes.slerp(to.axes, share),
            velocity: from.velocity.lerp(to.velocity, share),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particle_pool::draws::Draws;
    use crate::particle_pool::tests::close_vec;

    fn source() -> EffectSource {
        EffectSource {
            point: Vec3::new(5.0, 6.0, 7.0),
            normal: Vec3::Y * 2.0,
            shot: Some(Vec3::new(1.0, -1.0, 0.0).normalize()),
            axes: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            velocity: Vec3::ZERO,
        }
    }

    #[test]
    fn each_direction_resolves_and_falls_back_to_the_way_out() {
        use ParticleDirection::{Along, Normal, Reflect, Shot, Up};

        let floor = source();
        close_vec(floor.way(Normal), Vec3::Y);
        close_vec(floor.way(Shot), Vec3::new(1.0, -1.0, 0.0).normalize());
        close_vec(floor.way(Reflect), Vec3::new(1.0, 1.0, 0.0).normalize());
        // Turned with the source, whatever its length.
        for length in [1.0, 2.0, 1.0e30, 1.0e-30] {
            close_vec(floor.way(Along([length, 0.0, 0.0])), Vec3::NEG_Z);
        }

        let no_shot = EffectSource {
            normal: Vec3::X,
            shot: None,
            ..floor
        };
        for direction in [Normal, Shot, Reflect] {
            close_vec(no_shot.way(direction), Vec3::X);
        }
        close_vec(no_shot.way(Up), Vec3::Y);

        let nowhere = EffectSource {
            normal: Vec3::ZERO,
            ..no_shot
        };
        close_vec(nowhere.way(Normal), Vec3::Y);
    }

    #[test]
    fn a_spawn_area_fills_evenly_and_its_box_turns_with_the_source() {
        const STARTS: usize = 16_000;
        let source = source();
        let mut draws = Draws::new(9);
        let mut starts = |area| {
            (0..STARTS)
                .map(|_| {
                    let unit = [draws.unit(), draws.unit(), draws.unit()];
                    source.start(Some(area), unit) - source.point
                })
                .collect::<Vec<_>>()
        };
        let sphere = starts(SpawnArea::Sphere(2.0));
        let cuboid = starts(SpawnArea::Box([4.0, 2.0, 1.0]));
        for area in [&sphere, &cuboid] {
            for octant in 0..8 {
                let within = |offset: &&Vec3| {
                    (0..3).all(|axis| (offset[axis] > 0.0) == ((octant >> axis) & 1 == 1))
                };
                let share = area.iter().filter(within).count() as f32 * 8.0 / STARTS as f32;
                assert!((0.9..1.1).contains(&share), "octant {octant}: {share}");
            }
        }
        assert!(sphere.iter().all(|offset| offset.length() <= 2.001));
        // Half the volume lies within this share of the radius.
        let inner = sphere
            .iter()
            .filter(|offset| offset.length() < 2.0 * 0.5_f32.cbrt())
            .count() as f32;
        assert!((0.47..0.53).contains(&(inner / STARTS as f32)));
        // A quarter turn lays the long side along Z.
        let reach = cuboid
            .iter()
            .fold(Vec3::ZERO, |reach, offset| reach.max(offset.abs()));
        assert!(
            (reach - Vec3::new(0.5, 1.0, 2.0)).length() < 0.01,
            "{reach}"
        );
    }
}
