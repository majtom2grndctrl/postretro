// A capture run's clocks without its renderer: the script clock's reading, and a
// ghost-link step's path from the tick that queues it to the ticks that show it.
// See: context/lib/entity_model.md §7d

use glam::Vec3;
use postretro_foundation::{
    ARM_GHOST_LINK, DescriptorError, GhostStyle, GhostStyleDescriptor, GhostStyleRegistry,
};
use postretro_level_format::ghost_links::GhostMembers;
use postretro_level_loader::{CellData, CellLocatorChild, LevelWorld};

use super::super::advance::TICK_END;
use super::*;
use crate::ghost_links::app_test_fixtures::{LinkedApp, box_link};

const TICK: f32 = 1.0 / 60.0;
const INSIDE: Vec3 = Vec3::new(2.0, 1.0, 0.0);

#[test]
fn script_clock_reads_whole_seconds_at_whole_second_ticks() {
    for seconds in [0u32, 1, 90, 3600] {
        let read = script_time_after(seconds * 60);
        assert!((read - f64::from(seconds)).abs() < 1.0e-12, "{read}");
    }
}

/// One cell holding one disarmed link whose volume holds [`INSIDE`].
fn disarmed_link_app() -> LinkedApp {
    let mut world = LevelWorld::new_visibility_only(
        vec![CellData {
            bounds_min: Vec3::splat(-100.0),
            bounds_max: Vec3::splat(100.0),
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        }],
        Vec::new(),
        CellLocatorChild::Cell(0),
        Vec::new(),
        Vec::new(),
        false,
    )
    .expect("one-cell world");
    world.ghost_links.links = vec![box_link(
        4,
        (Vec3::new(0.0, 0.0, -5.0), Vec3::new(10.0, 4.0, 5.0)),
        (Vec3::ZERO, 0.0),
        (Vec3::new(-40.0, 0.0, 0.0), 0.0),
        false,
        GhostMembers::all(),
        "echo",
    )];
    let styles = GhostStyleRegistry::from_declarations(
        "test",
        [Ok::<_, DescriptorError>(GhostStyleDescriptor {
            name: "echo".to_string(),
            style: GhostStyle::FLOOR,
        })],
    );
    LinkedApp::new(&world, styles, &["wraith"])
}

/// Presents `linked`'s ghost links as [`CaptureRun`] does for `elapsed` seconds.
fn present_links(linked: &mut LinkedApp, elapsed: f32) {
    let links = &mut linked.app.presentation.ghost_links;
    links.step_elapsed(elapsed);
    let sources = links.single_player_sources();
    links.present_frame(&linked.ctx, sources, TICK_END);
}

// P30: an arm queued on tick k applies as tick k + 1 begins, so the ghost is
// first a member at k + 2 and ramps to full a quarter second after that.
#[test]
fn a_queued_arm_shows_its_ghost_from_the_tick_after_next() {
    const ARMED_ON: u32 = 3;
    let mut linked = disarmed_link_app();
    let wraith = linked.entity("wraith", INSIDE);
    present_links(&mut linked, 0.0);
    let strengths: Vec<Option<f32>> = (0..24)
        .map(|tick| {
            CaptureRun::begin_tick(tick, &mut linked.app.presentation, &linked.ctx);
            if tick == ARMED_ON {
                linked.step(linked.link(0), ARM_GHOST_LINK, serde_json::Value::Null);
            }
            linked
                .app
                .presentation
                .ghost_links
                .record_after_fixed_tick(&linked.ctx.registry.borrow(), None);
            present_links(&mut linked, TICK);
            linked.ghost(0, wraith).map(|ghost| ghost.membership)
        })
        .collect();
    // What a capture at `ARMED_ON + after` draws.
    let at = |after: u32| strengths[(ARMED_ON + after - 1) as usize];
    assert_eq!(at(1), None, "queued, not applied");
    for (after, expected) in [(2, 0.0), (3, 1.0 / 15.0), (7, 1.0 / 3.0), (17, 1.0)] {
        let strength = at(after).expect("a member once armed");
        assert!((strength - expected).abs() < 1e-3, "{after}: {strength}");
    }
}
