//! The host at a door between two levels, three rooms on either side of it, with
//! doors that hide or show the rooms past the seam. No renderer.
//! See: context/lib/testing_guide.md · context/lib/entity_model.md §7e

use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, KinematicMoverComponent, MoverCommand,
};
use postretro_level_loader::{
    CellData, CellLocatorChild, CellLocatorNodeData, LevelWorld, LoadedKinematicMover, PortalData,
};
use postretro_physics::kinematic_mover::apply_mover_command;
use postretro_physics::movement::seam_arrival::LandmarkRelative;

use std::time::Instant;

use super::lifecycle_load_tests::TestExit;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::frame_loop::offscreen_frame::OffscreenFrame;
use crate::frame_loop::tapped_triggers_tests::run_frame;
use crate::frame_timing::MAX_ACCUMULATOR;
use crate::runtime_movers::spawn_state_tests::door;
use crate::seam_transition::{SeamSight, Viewer};

/// Where the player's body stands, inside the running level's seam.
pub(super) const INSIDE: Vec3 = Vec3::new(21.0, 1.2, 1.0);
pub(super) const OUTSIDE: Vec3 = Vec3::new(-10.0, 1.2, -10.0);

/// Three rooms in a row along x. The seam reaches into the middle one, and a
/// doorway leads out of it each way: portal 0 to the west, 1 to the east.
pub(super) const WEST: u32 = 0;
pub(super) const MIDDLE: u32 = 1;
pub(super) const EAST: u32 = 2;

/// The doors in them, as the level names each.
pub(super) const WEST_DOOR: u32 = 7;
const EAST_DOOR: u32 = 8;

pub(super) const SHUT: [bool; 2] = [true; 2];

/// An open cell from `min` to `max`, its portals not told yet.
pub(super) fn open_room(min: Vec3, max: Vec3) -> CellData {
    CellData {
        bounds_min: min,
        bounds_max: max,
        face_start: 0,
        face_count: 1,
        portal_ref_start: 0,
        portal_ref_count: 0,
        is_solid: false,
        is_exterior: false,
        is_drawable: true,
    }
}

/// A doorway across x at `min`, up to `max`, from `front_cell` to `back_cell`.
pub(super) fn doorway(min: Vec3, max: Vec3, front_cell: u32, back_cell: u32) -> PortalData {
    PortalData {
        polygon: vec![
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(min.x, max.y, min.z),
            Vec3::new(min.x, max.y, max.z),
            Vec3::new(min.x, min.y, max.z),
        ],
        front_cell: front_cell as usize,
        back_cell: back_cell as usize,
    }
}

/// `world` as the three rooms, `eye` in the middle of them, a door in each
/// doorway: shut until told to open, upward at 100 m/s.
pub(super) fn three_rooms(mut world: LevelWorld, eye: Vec3) -> LevelWorld {
    const HALF: Vec3 = Vec3::new(6.0, 20.0, 20.0);
    const FAR: f32 = 200.0;
    let (min, max) = (eye - HALF, eye + HALF);
    let room =
        |from: f32, to: f32| open_room(Vec3::new(from, min.y, min.z), Vec3::new(to, max.y, max.z));
    world.cells = vec![
        room(min.x - FAR, min.x),
        room(min.x, max.x),
        room(max.x, max.x + FAR),
    ];
    // Each room's portals, in the rooms' order.
    world.cell_portal_refs = vec![0, 0, 1, 1];
    for (cell, (start, count)) in world.cells.iter_mut().zip([(0, 1), (1, 2), (3, 1)]) {
        (cell.portal_ref_start, cell.portal_ref_count) = (start, count);
    }
    let doorway = |x: f32, front, back| {
        let at = |corner: Vec3| Vec3::new(x, corner.y, corner.z);
        doorway(at(min), at(max), front, back)
    };
    world.portals = vec![doorway(min.x, WEST, MIDDLE), doorway(max.x, MIDDLE, EAST)];
    world.has_portals = true;
    let split = |at: f32, front, back| CellLocatorNodeData {
        plane_normal: Vec3::X,
        plane_distance: at,
        front,
        back,
    };
    let cell = |id: u32| CellLocatorChild::Cell(id as usize);
    world.cell_locator_root = CellLocatorChild::Node(0);
    world.cell_locator_nodes = vec![
        split(min.x, CellLocatorChild::Node(1), cell(WEST)),
        split(max.x, cell(EAST), cell(MIDDLE)),
    ];
    let doors = [min.x, max.x].into_iter().enumerate();
    world.kinematic_geometry.movers = doors
        .map(|(portal, x)| {
            let at = Vec3::new(x, eye.y, eye.z);
            let mut door = door(at, at + Vec3::Y * 8.0).movers.remove(0);
            door.mover_id = [WEST_DOOR, EAST_DOOR][portal];
            door.sealed_portal_ids = vec![portal as u32];
            door
        })
        .collect();
    world
}

/// Where a body at `position` in the running level's door seam stands past it.
pub(super) fn arrives_from(position: Vec3) -> Vec3 {
    let offset = position - SOURCE_LANDMARK;
    destination_body(&LandmarkRelative::at_rest(offset, 0.0, 0.0))
}

/// The host inside the running level's door seam, and the level past it held:
/// each side three rooms about that player's eye there, edited.
pub(super) struct Doorway {
    pub(super) app: App,
    /// The cell the local player's eye is in.
    pub(super) cell: u32,
}

impl Doorway {
    pub(super) fn with(
        edit_running: impl FnOnce(&mut LevelWorld),
        edit_held: impl FnOnce(&mut LevelWorld),
    ) -> Self {
        let mut seam = Self::loading(edit_running);
        seam.deliver(edit_held);
        seam
    }

    /// The level past the door is on its way.
    pub(super) fn loading(edit: impl FnOnce(&mut LevelWorld)) -> Self {
        Self::loading_from(edit, |app, running| install(app, SOURCE, running))
    }

    /// [`Self::loading`], its running level installed by `install`.
    pub(super) fn loading_from(
        edit: impl FnOnce(&mut LevelWorld),
        install: impl FnOnce(&mut App, LevelWorld),
    ) -> Self {
        let mut running = three_rooms(two_seam_world(THIRD), player_eye(INSIDE));
        running.seam_windows = windows(&[&[MIDDLE], &[EAST]]);
        edit(&mut running);
        let mut app = seam_app();
        install(&mut app, running);
        frame(&mut app, MIDDLE);
        frame(&mut app, MIDDLE);
        Self { app, cell: MIDDLE }
    }

    pub(super) fn deliver(&mut self, edit: impl FnOnce(&mut LevelWorld)) {
        let mut beyond = three_rooms(beyond_the_door(), player_eye(arrives_from(INSIDE)));
        beyond.seam_windows = windows(&[&[MIDDLE]]);
        edit(&mut beyond);
        deliver(&mut self.app, beyond, Some(&[MIDDLE]));
    }

    pub(super) fn shut() -> Self {
        Self::with(|_| (), |_| ())
    }

    /// Both sides' answers for the host, standing inside the seam: off it but
    /// for the asking, since a tick in there asks for the next level.
    pub(super) fn sight(&self) -> SeamSight {
        let host = local_pawn(&self.app);
        place(&self.app, host, INSIDE, 0.0, Vec3::ZERO);
        let sight = self.host_sight();
        place(&self.app, host, OUTSIDE, 0.0, Vec3::ZERO);
        sight
    }

    pub(super) fn host_sight(&self) -> SeamSight {
        let arrivals = self.app.mapped_arrivals(DOOR_SEAM).expect("a held level");
        assert!(arrivals[0].inside_seam);
        assert_eq!(arrivals[0].viewer, Viewer::Local);
        let mut doors = self.app.live_doors().expect("a running level");
        let sight = self.app.seam_sight(DOOR_SEAM, &arrivals[0], &mut doors);
        sight.expect("both sides have a window")
    }

    /// The host stands at `position`, at rest.
    pub(super) fn stand_host(&self, position: Vec3) {
        place(&self.app, local_pawn(&self.app), position, 0.0, Vec3::ZERO);
    }

    /// A redraw boundary: its requests, a queued swap, the load it picked, and
    /// the poll of that load.
    pub(super) fn boundary(&mut self) {
        self.app.change_levels();
        self.app.dispatch_prefetch_target();
        self.app.poll_beside_level_load(&TestExit::default());
    }

    /// Frames pass until the held level's script has a VM to run in.
    pub(super) fn build_script_vm(&mut self) {
        while !self.app.held_script_vm_is_built() {
            self.app.poll_beside_level_load(&TestExit::default());
        }
    }

    /// Whoever entered a seam sets it off, and the frame asks about its seams.
    pub(super) fn evaluate(&mut self, now: Instant) {
        trigger_tick(&mut self.app);
        let _ = self.app.evaluate_seams(now);
    }

    /// [`Self::evaluate`] after `from`, up to `until`: often enough that the
    /// clock of a wait counts all of it.
    pub(super) fn evaluate_over(&mut self, from: Instant, until: Instant) {
        let mut now = from;
        while now < until {
            now = until.min(now + MAX_ACCUMULATOR);
            self.evaluate(now);
        }
    }

    /// The rest a frame does of its seams.
    pub(super) fn finish_frame(&mut self) {
        self.app.pick_seam_level_request();
        self.app.step_seams(self.cell);
        self.app.settle_held_prefetch();
    }

    /// A whole frame, evaluated at `now`, whose tick moves nothing.
    pub(super) fn frame(&mut self, now: Instant) {
        self.boundary();
        self.evaluate(now);
        self.finish_frame();
    }

    /// The level running now.
    pub(super) fn runs(&self) -> String {
        self.app.running_level_identity()
    }

    /// A tick, up to where a frame asks about its seams.
    pub(super) fn tick(&mut self) {
        run_frame(&mut self.app, &[], 1);
    }

    /// The rest of that frame, and the doors it drew shut.
    pub(super) fn draw(&mut self) -> Vec<bool> {
        OffscreenFrame::owing(&mut self.app, 0).play(&mut self.app, &TestExit::default());
        self.drawn().to_vec()
    }

    /// The doors the last frame drew shut.
    pub(super) fn drawn(&self) -> &[bool] {
        &self.app.presentation.blocked_portals
    }

    /// The running level's east door as it stands.
    pub(super) fn east(&self) -> (EntityId, KinematicMoverComponent) {
        door_in(&self.app, EAST_DOOR)
    }

    /// Tell that door `command`, as a script does.
    pub(super) fn tell_east(&self, command: MoverCommand) {
        tell_door(&self.app, EAST_DOOR, command);
    }
}

/// The running level's door `mover_id` as it stands.
fn door_in(app: &App, mover_id: u32) -> (EntityId, KinematicMoverComponent) {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    registry
        .iter_with_kind(ComponentKind::KinematicMover)
        .find_map(|(id, value)| match value {
            ComponentValue::KinematicMover(mover) if mover.mover_id == mover_id => {
                Some((id, mover.clone()))
            }
            _ => None,
        })
        .expect("a door of the level's")
}

/// Tell that door `command`, as a script does.
pub(super) fn tell_door(app: &App, mover_id: u32, command: MoverCommand) {
    let (id, mut mover) = door_in(app, mover_id);
    apply_mover_command(&mut mover, &command);
    let ctx = script_ctx(app);
    ctx.registry.borrow_mut().set_component(id, mover).unwrap();
}

pub(super) fn east_door(world: &mut LevelWorld) -> &mut LoadedKinematicMover {
    &mut world.kinematic_geometry.movers[1]
}
