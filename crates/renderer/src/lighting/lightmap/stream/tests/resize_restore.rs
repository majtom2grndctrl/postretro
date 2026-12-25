// GPU proofs that pools whose size a session changed go back to what the level's install built, whatever the change had come to, with nothing the session asked of them.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency; Seam windows), §7.8

use postretro_render_cpu::lightmap_pool::{GrowthHold, PoolResize};

use super::super::{LightmapPoolResize, LightmapPoolResizeEnd};
use super::resize_fixtures::*;
use super::resize_rebind::Bound;
use super::*;
use crate::render::UPLOAD_STAGING_BLOCK_BYTES;
use crate::render::uploads::stream_landing::LandingPolicy;

/// How far a session's resizes had come when the pools went back.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Reached {
    /// A shrink copies into its generation and table, a slice still out.
    Copying,
    /// A shrink swapped; the old generation's work is not done.
    Shrunk,
    /// The pool is back at its first size by a regrow, its end not read.
    Regrown,
}

fn step(level: &mut Bound) {
    level.resources.settle_stream_plan();
    level.drain(batch(1, None, vec![], vec![])).unwrap();
}

fn bring_to(level: &mut Bound, kind: PoolKind, reached: Reached) {
    level.shrink(kind);
    if reached == Reached::Copying {
        while level.state().counters().shrink_copy_commands[kind] == 0 {
            step(level);
        }
        assert!(level.state().stream_out(), "a slice is out");
        assert!(level.state().counters().growing_pool_bytes[kind] > 0);
        return;
    }
    while level.state().counters().shrinks[kind] == 0 {
        step(level);
    }
    if reached == Reached::Shrunk {
        let retiring = level.state().retiring_pool_mut(kind).expect("retiring");
        retiring.hold_completion();
        return;
    }
    while level.state().model().size_change_open() || level.state().model().retiring(kind) {
        let device = &level.ctx.device;
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        step(level);
    }
    let regrow = PoolResize::Regrow(WIDE_OPEN[kind]);
    let bound = LightmapPoolResize::Regrow(WIDE_OPEN[kind]);
    assert!(level.state().ask_layers(kind, bound, regrow));
    while level.state().counters().regrows[kind] == 0 {
        step(level);
    }
}

/// Everything a caller can ask of a level's pool sizes, standing.
fn ask_everything(level: &mut Bound, kind: PoolKind) {
    let state = level.state();
    state.permit_resize(false);
    state.model.permit_growth(false);
    state.model.hold_growth(GrowthHold::WhilePlanning);
    let shrink = PoolResize::Shrink(TIGHT[kind]);
    assert!(state.ask_layers(kind, LightmapPoolResize::Shrink(TIGHT[kind]), shrink));
}

fn assert_nothing_asked(state: &mut LightmapStreamState) {
    for kind in PoolKind::ALL {
        assert_eq!(state.asked_resize(kind), None);
        assert_eq!(state.next_step(kind), None);
        assert_eq!(state.take_resize_end(kind), None);
    }
    assert_eq!(state.model().growth_hold(), GrowthHold::ThroughSwap);
    assert!(!state.model().level_held());
    assert!(state.may_resize());
}

/// A session after the restore: [`KEPT`] from its reset until all are in.
fn next_session(level: &mut Bound) {
    let ready = KEPT
        .map(|block| prepared(&level.fixture, 2, block))
        .collect();
    let targets = KEPT.map(mandatory).collect();
    level
        .drain(batch(2, Some(targets), vec![], ready))
        .expect("the next session drains");
    for _ in 0..4 {
        level.resources.settle_stream_plan();
        level.drain(batch(2, None, vec![], vec![])).unwrap();
    }
    assert!(level.residents.iter().copied().eq(KEPT));
}

fn table(level: &mut Bound) -> Vec<u8> {
    let table = (**level.state().table()).clone();
    read_buffer(&level.ctx, &table)
}

// Whatever a session's resize had come to, the restored pools and table are
// the install's: first sizes, nothing resident, no second generation or table
// on the ledger, both bind groups over the new ones, and no ask, refusal, hold
// or end left. The next session places as it would over a fresh install, and
// can shrink in its turn.
#[test]
fn a_restore_undoes_a_resize_however_far_it_had_come() {
    let test = "a_restore_undoes_a_resize_however_far_it_had_come";
    for kind in PoolKind::ALL {
        for reached in [Reached::Copying, Reached::Shrunk, Reached::Regrown] {
            let what = format!("{kind:?} {reached:?}");
            let Some(mut level) = Bound::new(test) else {
                return;
            };
            let first = level.held_once_idle();
            bring_to(&mut level, kind, reached);
            ask_everything(&mut level, kind);
            let groups = level.groups();

            let restored = level
                .resources
                .restore_first_generation(&level.ctx.device, &level.queue);
            assert!(restored, "{what}");
            level.residents.clear();
            let bound = level.groups();
            assert!(bound[0] != groups[0] && bound[1] != groups[1], "{what}");
            level.assert_draws_residents();
            assert_nothing_asked(level.state());
            let counters = level.state().counters();
            assert_eq!(counters.pool_layers, WIDE_OPEN, "{what}");
            assert_eq!(counters.retiring_pool_bytes.total(), 0, "{what}");
            assert_eq!(counters.growing_pool_bytes.total(), 0, "{what}");
            assert_eq!(level.resources.retiring_bytes(), 0, "{what}");
            assert_eq!(level.held_once_idle(), first, "{what}: a row is left");

            level.attach();
            next_session(&mut level);
            level.assert_draws_residents();
            let mut fresh = Bound::new(test).expect("a GPU ran the first");
            fresh.resources = sized_resources(&fresh.ctx, &fresh.fixture, WIDE_OPEN, 1);
            fresh.residents.clear();
            fresh.attach();
            let policy = LandingPolicy::FixedCount(1);
            fresh.resources.set_stream_landing_policy(policy);
            next_session(&mut fresh);
            assert_eq!(table(&mut level), table(&mut fresh), "{what}");
            assert_eq!(level.state().counters().pool_layers, WIDE_OPEN, "{what}");
            assert_eq!(level.state().counters().shrinks.total(), 0, "{what}");

            level.state().model.plan_off_thread();
            level.shrink(kind);
            for _ in 0..64 {
                level.resources.settle_stream_plan();
                level.drain(batch(2, None, vec![], vec![])).unwrap();
            }
            let end = level.state().take_resize_end(kind);
            assert_eq!(end, Some(LightmapPoolResizeEnd::Done), "{what}");
            level.assert_draws_residents();
        }
    }
}

// Pools no drain has reached are kept, and still forget what was asked of
// them before the first: each ask, each refusal, the hold, and a decline.
#[test]
fn a_restore_of_unused_pools_forgets_what_was_asked_of_them() {
    let test = "a_restore_of_unused_pools_forgets_what_was_asked_of_them";
    let Some(ctx) = bc_gpu_or_skip(test) else {
        return;
    };
    let queue = crate::render::uploads::UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
    let fixture = fixture(&SCATTERED);
    let mut resources = sized_resources(&ctx, &fixture, WIDE_OPEN, 0);
    let live = |resources: &LightmapResources| -> Vec<wgpu::Texture> {
        let state = resources.stream_state().unwrap();
        PoolKind::ALL
            .iter()
            .flat_map(|&kind| state.pools[kind].as_ref().unwrap().live.all())
            .map(|texture| (**texture).clone())
            .collect()
    };
    let before = live(&resources);
    let state = resources.stream_state_mut().unwrap();
    for kind in PoolKind::ALL {
        let shrink = PoolResize::Shrink(TIGHT[kind]);
        assert!(state.ask_layers(kind, LightmapPoolResize::Shrink(TIGHT[kind]), shrink));
        let step = state.next_step(kind).expect("control: it stands");
        assert!(step.staging_bytes >= UPLOAD_STAGING_BLOCK_BYTES);
    }
    state.permit_resize(false);
    state.model.permit_growth(false);
    state.model.hold_growth(GrowthHold::WhilePlanning);
    resources.drop_stream_batches(&ctx.device);
    assert!(resources.resizable_stream().is_none(), "control: declined");

    assert!(!resources.restore_first_generation(&ctx.device, &queue));
    assert_eq!(live(&resources), before, "nothing was built");
    assert_nothing_asked(resources.stream_state_mut().unwrap());
    // Refused no longer: the first ask after it runs.
    let state = resources.stream_state_mut().unwrap();
    state.model.plan_off_thread();
    let shrink = PoolResize::Shrink(TIGHT.lightmap);
    let kind = PoolKind::Lightmap;
    assert!(state.ask_layers(kind, LightmapPoolResize::Shrink(TIGHT.lightmap), shrink));
    for drains in 0..64 {
        resources.settle_stream_plan();
        let reset = (drains == 0).then(Vec::new);
        resources
            .drain_streaming(&ctx.device, &queue, batch(1, reset, vec![], vec![]))
            .expect("the drain runs");
    }
    let end = resources.stream_state_mut().unwrap().take_resize_end(kind);
    assert_eq!(end, Some(LightmapPoolResizeEnd::Done));
}
