//! The host's march of a client's splash shot against doors its cursor stands
//! inside between ticks: a gate shots pass lets it fly on, and a door that
//! stops them strikes it where it is and shields its far side.
//! See: context/lib/networking.md §Combat authority

use glam::Quat;

use super::allegiance_shot_tests::client_leaves;
use super::see_through_shot_tests::{assert_blast_at, hurt, rocket_fixture};
use super::*;
use crate::collision::moving::MoverCollider;
use crate::collision::test_movers::{
    DoorPoses, PANEL_REACH, POST_REACH, panelled_door, surfaced_door_slab, trimmed_door_slab,
};
use crate::collision::test_surfaces::{SurfacedLevel, TextureSurface, fence, glass};

const DOOR: u32 = 3;
/// Where every door here hangs: a tick starts with the cursor at its middle.
const DOOR_X: f32 = 3.0;
/// Half the thickness of a door that holds a whole tick's metre of travel.
const THICK: f32 = 0.7;
const WALL: f32 = 8.0;
const RADII: [f32; 2] = [0.0, 0.1];
/// Held still, and lifted this far before each tick.
const RISES: [f32; 2] = [0.0, 0.05];

/// A gate of cutout faces and opaque edges.
fn gate() -> MoverCollider {
    trimmed_door_slab(DOOR, THICK, 3.0, 2.0, fence())
}

fn glass_door() -> MoverCollider {
    surfaced_door_slab(DOOR, THICK, 3.0, 2.0, glass())
}

/// A wall, and a fence on each side of the door before it.
fn fenced_level() -> CollisionWorld {
    SurfacedLevel::default()
        .with_pane(Vec3::X, 1.5, 0.1, fence())
        .with_pane(Vec3::X, 6.0, 0.1, fence())
        .with_pane(Vec3::X, WALL, 0.1, TextureSurface::Opaque)
        .build()
}

/// What the shot's client does before the door matters.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Client {
    /// It declares its impact on the wall.
    Declares,
    /// It leaves with its shot undeclared.
    Leaves,
}

const CLIENTS: [Client; 2] = [Client::Declares, Client::Leaves];

/// One client splash shot marching along +X, a metre a tick.
struct March {
    fixture: HitIngestFixture,
    /// The last tick marched.
    tick: u32,
    /// Beside the flight: before the door, behind it, and before the wall.
    bystanders: [EntityId; 3],
}

impl March {
    fn new(radius: f32) -> Self {
        let mut fixture = rocket_fixture(fenced_level(), radius);
        let bystanders =
            [1.9, 4.1, 7.5].map(|x| fixture.spawn_splash_target(Vec3::new(x, 0.0, 0.8)));
        Self {
            tick: fixture.shot_mut().fire_tick,
            fixture,
            bystanders,
        }
    }

    /// Bind the client's declaration of a surface it struck at `x`.
    fn declare(&mut self, x: f32) {
        let contact = world_contact(Vec3::new(x, 0.0, 0.0), Vec3::NEG_X);
        let declaration = self.fixture.declaration(vec![contact]);
        assert!(self.fixture.ingest_result(7, &declaration).deferred);
    }

    /// Hang `door` across the path, its middle `aside` of it along Z.
    fn hang(&mut self, door: MoverCollider, aside: f32) {
        self.fixture.movers = vec![door];
        self.fixture.poses =
            DoorPoses::default().place(DOOR, Vec3::new(DOOR_X, -1.0, aside), Quat::IDENTITY);
    }

    /// March up to `ticks` ticks, lifting the door by `rise` before each; what
    /// the release settled, if one came.
    fn run(&mut self, ticks: u32, rise: f32) -> Option<HitDeclarationResult> {
        (0..ticks).find_map(|_| {
            if let Some(door) = self.fixture.poses.0.get_mut(&DOOR) {
                door.position.y += rise;
            }
            self.tick += 1;
            let released = self.fixture.march_tick(self.tick).pop();
            released.map(|released| released.result)
        })
    }

    /// March to the release.
    fn land(&mut self, rise: f32) -> HitDeclarationResult {
        self.run(12, rise).expect("the march releases at a contact")
    }

    fn hurt(&self) -> [bool; 3] {
        self.bystanders.map(|target| hurt(&self.fixture, target))
    }
}

/// Fly a shot of `client` at a door hung `aside` of its path after
/// `open_ticks` ticks; the march, and what its release settled.
fn fly(
    client: Client,
    radius: f32,
    open_ticks: u32,
    door: MoverCollider,
    aside: f32,
    rise: f32,
) -> (March, HitDeclarationResult) {
    let mut march = March::new(radius);
    if client == Client::Declares {
        march.declare(WALL - radius);
    }
    assert!(
        march.run(open_ticks, 0.0).is_none(),
        "nothing before the door"
    );
    march.hang(door, aside);
    if client == Client::Leaves {
        client_leaves(&mut march.fixture, &mut PendingHitDeclarations::new());
    }
    let result = march.land(rise);
    (march, result)
}

#[test]
fn march_flies_on_through_a_gate_shut_or_closing_over_it_and_stops_at_a_glass_door() {
    for client in CLIENTS {
        for radius in RADII {
            for rise in RISES {
                // Shut from the start, and shut over the cursor after 3 ticks.
                for (open_ticks, struck_at) in [(0, DOOR_X - THICK - radius), (3, DOOR_X)] {
                    let what =
                        format!("{client:?}, radius {radius}, rising {rise}, open {open_ticks}");

                    let (march, result) = fly(client, radius, open_ticks, gate(), 0.0, rise);
                    assert_blast_at(&result, WALL - radius, &format!("gate, {what}"));
                    assert_eq!(march.hurt(), [false, false, true], "gate, {what}");

                    let (march, result) = fly(client, radius, open_ticks, glass_door(), 0.0, rise);
                    assert_blast_at(&result, struck_at, &format!("glass, {what}"));
                    assert_eq!(march.hurt(), [true, false, false], "glass, {what}");
                }
            }
        }
    }
}

#[test]
fn march_is_struck_inside_a_doors_frame_and_flies_on_inside_its_infill() {
    let panel = (POST_REACH + PANEL_REACH) * 0.5;
    for client in CLIENTS {
        for radius in RADII {
            for (across, lands_at, hurt, brush) in [
                (0.0, DOOR_X, [true, false, false], "frame"),
                (panel, WALL - radius, [false, false, true], "cutout infill"),
                (-panel, DOOR_X, [true, false, false], "glass panel"),
            ] {
                let door = panelled_door(DOOR, THICK, 3.0);
                let (march, result) = fly(client, radius, 3, door, -across, 0.05);
                let what = format!("{brush}, {client:?}, radius {radius}");
                assert_blast_at(&result, lands_at, &what);
                assert_eq!(march.hurt(), hurt, "{what}");
            }
        }
    }
}

// The client's impact point lies inside the door on the host: what it struck
// there is its own prediction's.
#[test]
fn march_blast_declared_inside_a_gate_reaches_both_sides_of_it() {
    for radius in RADII {
        for rise in RISES {
            for (door, lands_at, hurt, name) in [
                (gate(), DOOR_X, [true, true, false], "gate"),
                (
                    glass_door(),
                    DOOR_X - THICK - radius,
                    [true, false, false],
                    "glass",
                ),
            ] {
                let mut march = March::new(radius);
                march.declare(DOOR_X);
                march.hang(door, 0.0);
                let result = march.land(rise);
                let what = format!("{name}, radius {radius}, rising {rise}");
                assert_blast_at(&result, lands_at, &what);
                assert_eq!(march.hurt(), hurt, "{what}");
            }
        }
    }
}
