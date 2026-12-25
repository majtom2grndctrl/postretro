// Projectiles and blasts a door closes over, and flights that cross one: the brush at the centre decides.
// See: context/lib/entity_model.md §Components (Splash), §7 · context/lib/networking.md §Combat authority
use postretro_entities::LiveFriendlyFire;

use super::*;
use crate::collision::test_movers::{
    BoxBrush, PANEL_REACH, POST_REACH, boxed_mover, panelled_door, trimmed, trimmed_door_slab,
};
use crate::collision::test_surfaces::{SurfacedLevel, fence, glass, stopping_fence};

/// A point shot and a rocket.
const RADII: [f32; 2] = [0.0, 0.1];
const PEERS: [Peer; 2] = [Peer::Host, Peer::Client];
const WALL: f32 = 9.0;
/// Every flight here ends within this many steps of a metre.
const FLIGHT_STEPS: usize = 12;
/// GJK leaves a ball's contact this close to the exact distance.
const EPS: f32 = 1.0e-3;
/// Half the thickness of a door that holds a whole step's travel.
const THICK: f32 = 0.7;
/// Held still, and lifted this far before each step.
const RISES: [f32; 2] = [0.0, 0.05];

/// A gate of cutout faces and opaque edges, 4 m wide.
fn gate(half_thickness: f32) -> MoverCollider {
    trimmed_door_slab(DOOR, half_thickness, 3.0, 2.0, fence())
}

/// The same brush in the level, where [`hang`] puts it at `z`.
fn gate_in_the_level(half_thickness: f32, z: f32) -> SurfacedLevel {
    const EDGE: TextureSurface = TextureSurface::Opaque;
    SurfacedLevel::default().with_sided_box(
        Vec3::new(-2.0, -1.0, z - half_thickness),
        Vec3::new(2.0, 2.0, z + half_thickness),
        [fence(), fence(), EDGE, EDGE, EDGE, EDGE],
    )
}

/// A door of `surface` on every side, thick enough to hold a step.
fn thick_door(surface: TextureSurface) -> MoverCollider {
    surfaced_door_slab(DOOR, THICK, 3.0, 2.0, surface)
}

/// `level` closed by an opaque wall down the -Z flight line, and no door.
fn walled(level: SurfacedLevel) -> Rig {
    let mut rig = Rig::new(
        level
            .with_pane(Vec3::NEG_Z, WALL, 0.1, TextureSurface::Opaque)
            .build(),
    );
    rig.movers.clear();
    rig
}

fn hang(rig: &mut Rig, door: MoverCollider, z: f32) {
    rig.movers = vec![door];
    rig.close_door_at(z);
}

fn assert_one_contact(contacts: &[Vec3], expected: Vec3, what: &str) {
    let [contact] = contacts else {
        panic!("{what}: one contact: {contacts:?}");
    };
    assert!(
        contact.distance(expected) < EPS,
        "{what}: {contact} against {expected}"
    );
}

/// Whose simulation flies the rocket.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Peer {
    Host,
    Client,
}

impl Peer {
    fn launch(self, rig: &Rig, from: Vec3, direction: Vec3, radius: f32) -> EntityId {
        let rocket = rig.rocket(from, direction, radius, None);
        if self == Self::Client {
            rig.edit_rocket(rocket, |component| {
                component.predicted_shot_id = Some(postretro_foundation::ShotId::from_parts(
                    4,
                    1,
                    postretro_foundation::ActivationLane::Primary,
                    0,
                ));
            });
        }
        rocket
    }

    /// Step every rocket once; the points they struck.
    fn step(self, rig: &Rig) -> Vec<Vec3> {
        if self == Self::Host {
            return rig.step();
        }
        let mut impacts = Vec::new();
        advance_predicted(
            rig.registry(),
            LiveFriendlyFire::engine_defaults(),
            &rig.world(),
            &HitZoneStore::new(),
            0.0,
            STEP,
            &mut |resolution| {
                if let PredictedProjectileResolution::Impact { impact, .. } = resolution {
                    impacts.push(impact.point);
                }
            },
        );
        impacts
    }

    /// Fly one rocket to its end; every point it struck.
    fn fly(self, rig: &Rig, from: Vec3, direction: Vec3, radius: f32) -> Vec<Vec3> {
        let rocket = self.launch(rig, from, direction, radius);
        let contacts = (0..FLIGHT_STEPS).flat_map(|_| self.step(rig)).collect();
        assert!(!rig.exists(rocket), "the rocket ends at its contact");
        contacts
    }

    /// Fly a rocket from (`x`, 0, 0) for three steps, close `door` over it at
    /// z = -3 and fly on, lifting the door by `rise` before each step. Every
    /// point it struck.
    fn fly_closed_over(
        self,
        rig: &mut Rig,
        door: MoverCollider,
        x: f32,
        radius: f32,
        rise: f32,
    ) -> Vec<Vec3> {
        let rocket = self.launch(rig, Vec3::X * x, Vec3::NEG_Z, radius);
        for _ in 0..3 {
            assert!(self.step(rig).is_empty(), "nothing before the door");
        }
        hang(rig, door, -3.0);
        let mut contacts = Vec::new();
        for _ in 3..FLIGHT_STEPS {
            rig.raise_door(rise);
            contacts.extend(self.step(rig));
        }
        assert!(!rig.exists(rocket), "the rocket ends at its contact");
        contacts
    }
}

#[test]
fn projectile_a_gate_closes_over_flies_on_and_a_door_that_stops_shots_strikes_it() {
    for peer in PEERS {
        for rise in RISES {
            for radius in RADII {
                let closed_over = |door| {
                    let mut rig = walled(SurfacedLevel::default());
                    peer.fly_closed_over(&mut rig, door, 0.0, radius, rise)
                };
                let what = format!("{peer:?}, rising {rise}, radius {radius}");
                assert_one_contact(
                    &closed_over(gate(THICK)),
                    Vec3::NEG_Z * (WALL - radius),
                    &format!("gate, {what}"),
                );
                for surface in [glass(), stopping_fence(), TextureSurface::Opaque] {
                    assert_one_contact(
                        &closed_over(thick_door(surface)),
                        Vec3::NEG_Z * 3.0,
                        &format!("{surface:?}, {what}"),
                    );
                }
            }
        }
    }
}

#[test]
fn projectile_a_gate_closes_over_still_strikes_the_target_beyond() {
    for (door, hurt) in [(gate(THICK), true), (thick_door(glass()), false)] {
        let mut rig = walled(SurfacedLevel::default());
        let target = rig.target(Vec3::new(0.0, 0.0, -8.0));
        let contacts = Peer::Host.fly_closed_over(&mut rig, door, 0.0, 0.1, 0.0);
        assert_eq!(contacts.len(), 1, "{contacts:?}");
        assert_eq!(rig.health(target) < 20.0, hurt);
    }
}

#[test]
fn one_door_strikes_by_its_frame_and_lets_a_shot_fly_on_through_its_infill() {
    let panel = (POST_REACH + PANEL_REACH) * 0.5;
    for peer in PEERS {
        for rise in RISES {
            for radius in RADII {
                // The door's +Z side stands at +X once it is across the flight.
                for (x, z, brush) in [
                    (0.0, -3.0, "frame"),
                    (panel, radius - WALL, "cutout infill"),
                    (-panel, -3.0, "glass panel"),
                ] {
                    let mut rig = walled(SurfacedLevel::default());
                    let door = panelled_door(DOOR, THICK, 3.0);
                    let contacts = peer.fly_closed_over(&mut rig, door, x, radius, rise);
                    let what = format!("{brush}, {peer:?}, rising {rise}, radius {radius}");
                    assert_one_contact(&contacts, Vec3::new(x, 0.0, z), &what);
                }
            }
        }
    }
}

/// Launch distances spread across one step's travel.
fn launch_distances() -> impl Iterator<Item = f32> {
    (0..16).map(|sixteenth| sixteenth as f32 / 16.0)
}

#[test]
fn projectile_fired_square_through_a_gate_passes_from_every_launch_distance() {
    // The thin gate holds a step's start at some distances, the thick at all;
    // the last radius is wider than its gate is thick.
    for (half_thickness, radius) in [
        (THICK, 0.0),
        (THICK, 0.1),
        (0.05, 0.0),
        (0.05, 0.1),
        (0.05, 0.5),
    ] {
        for distance in launch_distances() {
            let from = Vec3::NEG_Z * distance;
            let what = format!("half {half_thickness}, radius {radius}, from {distance}");
            let gated = || {
                let mut rig = walled(SurfacedLevel::default());
                hang(&mut rig, gate(half_thickness), -3.5);
                rig
            };
            let fenced = || walled(gate_in_the_level(half_thickness, -3.5));

            let at_the_wall = Vec3::NEG_Z * (WALL - radius);
            for rig in [gated(), fenced()] {
                for peer in PEERS {
                    let contacts = peer.fly(&rig, from, Vec3::NEG_Z, radius);
                    assert_one_contact(&contacts, at_the_wall, &format!("{peer:?}, {what}"));
                }
            }
            for rig in [gated(), fenced()] {
                let target = rig.target(Vec3::new(0.0, 0.0, -8.0));
                let contacts = Peer::Host.fly(&rig, from, Vec3::NEG_Z, radius);
                assert_eq!(contacts.len(), 1, "{what}: {contacts:?}");
                assert!(rig.health(target) < 20.0, "{what}: the target is struck");
            }
        }
    }
}

#[test]
fn projectile_that_enters_by_a_cutout_face_stops_at_the_opaque_edge_it_meets() {
    // In by the near face at x = 1.3, and on to the edge at x = 2 half-way
    // through the gate.
    let start = Vec3::new(-1.5, 0.0, 0.0);
    let direction = Vec3::new(1.0, 0.0, -1.0).normalize();
    for radius in RADII {
        for distance in launch_distances() {
            let mut gated = walled(SurfacedLevel::default());
            hang(&mut gated, gate(THICK), -3.5);
            let fenced = walled(gate_in_the_level(THICK, -3.5));
            for (rig, brush) in [(gated, "gate"), (fenced, "fence")] {
                for peer in PEERS {
                    let from = start + direction * distance;
                    assert_one_contact(
                        &peer.fly(&rig, from, direction, radius),
                        Vec3::new(2.0 - radius, 0.0, radius - 3.5),
                        &format!("{brush}, {peer:?}, radius {radius}, from {distance}"),
                    );
                }
            }
        }
    }
}

#[test]
fn projectile_crossing_an_infill_at_a_slant_stops_at_the_frame_face_beside_it() {
    // In by the infill's near face at x = 1.2, and on to the frame at x = 0.5.
    let start = Vec3::new(4.0, 0.0, 0.0);
    let direction = Vec3::new(-1.0, 0.0, -1.0).normalize();
    for peer in PEERS {
        for radius in RADII {
            for distance in launch_distances() {
                let mut rig = walled(SurfacedLevel::default());
                hang(&mut rig, panelled_door(DOOR, THICK, 3.0), -3.5);
                assert_one_contact(
                    &peer.fly(&rig, start + direction * distance, direction, radius),
                    Vec3::new(POST_REACH + radius, 0.0, radius - 3.5),
                    &format!("{peer:?}, radius {radius}, from {distance}"),
                );
            }
        }
    }
}

#[test]
fn projectile_crosses_a_fence_a_gate_and_a_second_fence_to_the_target_or_the_wall() {
    let gated = || {
        let mut rig = walled(
            SurfacedLevel::default()
                .with_pane(Vec3::NEG_Z, 2.0, 0.1, fence())
                .with_pane(Vec3::NEG_Z, 6.0, 0.1, fence()),
        );
        // A step starts with its centre inside the gate.
        hang(&mut rig, gate(0.05), -4.0);
        rig
    };
    for radius in [0.0, 0.1, 0.5] {
        for peer in PEERS {
            assert_one_contact(
                &peer.fly(&gated(), Vec3::ZERO, Vec3::NEG_Z, radius),
                Vec3::NEG_Z * (WALL - radius),
                &format!("{peer:?}, radius {radius}"),
            );
        }
        let rig = gated();
        let target = rig.target(Vec3::new(0.0, 0.0, -8.0));
        let contacts = Peer::Host.fly(&rig, Vec3::ZERO, Vec3::NEG_Z, radius);
        assert_eq!(contacts.len(), 1, "radius {radius}: {contacts:?}");
        assert!(rig.health(target) < 20.0, "radius {radius}");
    }
}

/// Close `door` over a rocket at z = -3 with a body just ahead of it, so that
/// it blasts inside the door whether or not the door strikes it. Whether the
/// targets on the near side and the far side were hurt.
fn blast_inside(door: MoverCollider, rise: f32) -> [bool; 2] {
    let mut rig = Rig::new(CollisionWorld::new());
    rig.movers.clear();
    // Off the flight line, so the rocket reaches the body untouched.
    let [near, far] = [-1.6, -4.4].map(|z| rig.target(Vec3::new(1.2, 0.0, z)));
    rig.target(Vec3::new(0.0, 0.0, -3.3));
    let rocket = rig.rocket(Vec3::ZERO, Vec3::NEG_Z, 0.0, Some(3.0));
    for _ in 0..3 {
        assert!(rig.step().is_empty(), "nothing before the door");
    }
    hang(&mut rig, door, -3.0);
    rig.raise_door(rise);
    assert_eq!(rig.step().len(), 1, "the blast goes off inside the door");
    assert!(!rig.exists(rocket));
    [near, far].map(|target| rig.health(target) < 20.0)
}

#[test]
fn blast_inside_a_gate_reaches_both_sides_and_one_inside_a_door_only_its_own() {
    for rise in RISES {
        assert_eq!(blast_inside(gate(THICK), rise), [true, true], "gate");
        for surface in [glass(), TextureSurface::Opaque] {
            assert_eq!(
                blast_inside(thick_door(surface), rise),
                [true, false],
                "{surface:?}"
            );
        }
    }
}

/// A brush as tall and wide as [`gate`], from `x0` to `x1` along the flight.
fn layer(x0: f32, x1: f32, sides: [TextureSurface; 6]) -> BoxBrush {
    BoxBrush {
        min: Vec3::new(x0, 0.0, -2.0),
        max: Vec3::new(x1, 3.0, 2.0),
        sides,
    }
}

// The walk back out of a stopping brush counts the faces it crosses. Bars that
// pass shots and lie sunk in the brush would use them all up, and the blast
// would then hurt nobody.
#[test]
fn blast_inside_a_frame_full_of_see_through_bars_still_gets_out_behind_it() {
    let opaque = [TextureSurface::Opaque; 6];
    // Every side opaque but the top.
    let mut bar = opaque;
    bar[3] = fence();
    let mut brushes = vec![layer(-THICK, THICK, opaque)];
    brushes.extend((0..9).map(|index| {
        let x0 = -0.6 + 0.06 * index as f32;
        layer(x0, x0 + 0.03, bar)
    }));
    let door = boxed_mover(DOOR, &brushes);
    assert_eq!(blast_inside(door, 0.0), [true, false]);
}

#[test]
fn blast_inside_a_frame_gets_out_through_whatever_is_laid_on_its_near_face() {
    // A gate there passes the sightline; glass stops shots too, so the walk
    // goes on out of it.
    for near in [fence(), glass()] {
        let door = boxed_mover(
            DOOR,
            &[
                layer(-THICK, -0.2, trimmed(near)),
                layer(-0.2, THICK, trimmed(TextureSurface::Opaque)),
            ],
        );
        assert_eq!(blast_inside(door, 0.0), [true, false], "{near:?}");
    }
}
