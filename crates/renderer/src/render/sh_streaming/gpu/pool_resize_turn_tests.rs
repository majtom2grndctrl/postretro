//! Whose turn it is to change a pool's size, and what the caller reads and
//! decides: a step takes the caller's word before it creates or moves
//! anything, waits for the last step's old pool, costs what it said, and lets
//! needed growth go ahead of a resize that waits.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use postretro_test_log_capture::LogCapture;

use super::limit_tests::hold_dense_retirement;
use super::pool_resize_support::{BRICK, Level, brick_layers};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_streaming::{
    ShPoolResize, ShPoolResizeEnd, ShPoolStep, ShPoolStepKind, ShPoolStepStage,
};

const OUTGREW: &str = "mandatory demand outgrew the SH dense pool";

/// Six one-brick clusters with every sparse family over `layers` layers,
/// `kept` resident at the slots their numbers give.
fn six_bricks(device: &GpuDevice, raw: &wgpu::Queue, layers: u32, kept: &[u32]) -> Level {
    let map = SyntheticMap::new([24, 4, 4], [1, 1, 1]);
    let mut level = Level::new(device, raw, map, brick_layers(layers), true);
    level.settle(&(0..layers).collect::<Vec<_>>(), kept);
    level
}

fn shrink(level: &mut Level, layers: u32) {
    let window = level.window(layers);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(window))
        .unwrap();
}

fn regrow(level: &mut Level, layers: u32) {
    let window = level.window(layers);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Regrow(window))
        .unwrap();
}

fn moved(level: &Level) -> u64 {
    let counters = &level.f.state.growth.counters;
    counters.nodes_moved + counters.rows_moved
}

#[test]
fn a_shrink_neither_moves_nor_creates_until_the_caller_permits_it() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH resize permission") else {
        return;
    };
    let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
    level.f.state.growth.slice_bound = (1, 1, 4096);
    level.f.state.permit_pool_resize(false);
    shrink(&mut level, 2);
    for _ in 0..8 {
        level.step();
    }
    assert!(level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Waiting));
    assert_eq!(moved(&level), 0, "refused before it begins");

    // Permitted it moves; refused part-way it stands where it is.
    level.f.state.permit_pool_resize(true);
    level.step_until("a record moved", |level, _| moved(level) > 0);
    level.f.state.permit_pool_resize(false);
    let at = moved(&level);
    for _ in 0..8 {
        level.step();
    }
    assert_eq!(moved(&level), at);
    assert!(level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Clearing));

    // Refused once the pool is clear, it creates nothing.
    level.f.state.permit_pool_resize(true);
    level.step_until("the pool is clear", |level, _| {
        level.f.state.growth.is_creating()
    });
    level.f.state.permit_pool_resize(false);
    for _ in 0..8 {
        level.step();
    }
    assert!(level.created().is_empty());
    assert!(level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Clearing));

    level.f.state.permit_pool_resize(true);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(2));
    assert_eq!(level.created().len(), 1);
    eprintln!("[ShResize] each step waited for the caller; ran on GPU");
}

#[test]
fn a_shrink_taken_back_before_its_generation_leaves_the_pool_as_good() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH resize withdrawn") else {
        return;
    };
    // Not begun.
    let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
    shrink(&mut level, 2);
    assert!(level.f.state.withdraw_pool_resize());
    level.step();
    assert_eq!((level.step_now(), moved(&level)), (None, 0));

    // Moving.
    level.f.state.growth.slice_bound = (1, 1, 4096);
    shrink(&mut level, 2);
    level.step_until("a record moved", |level, _| moved(level) > 0);
    assert!(level.f.state.withdraw_pool_resize());
    assert_eq!(level.f.state.asked_pool_resize(), None);
    for _ in 0..8 {
        level.step();
    }
    assert_eq!(level.step_now(), None);
    assert!(level.created().is_empty());
    assert_eq!(level.f.state.take_pool_resize_end(), None);
    assert_eq!(level.shape(), brick_layers(6));
    // Its whole size takes installs again.
    for cluster in 0..4 {
        level.want(cluster);
    }
    assert_eq!(level.step().placed, [0, 1, 2, 3]);
    level.assert_one_owner();

    // Its generation asked for: it finishes.
    let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
    shrink(&mut level, 2);
    level.step_until("the shrink copies", |level, _| {
        level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Copying)
    });
    assert!(!level.f.state.withdraw_pool_resize());
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(2));
    eprintln!("[ShResize] a withdrawn shrink left the pool whole; ran on GPU");
}

/// The dense families alone to `layers`, the sparse ones to `rows`.
fn shrink_to(level: &mut Level, layers: u32, rows: u32) {
    let bound = level.window_of(layers * BRICK * 100 / 125, rows);
    level
        .f
        .state
        .ask_pool_resize(ShPoolResize::Shrink(bound))
        .unwrap();
}

/// Neither a planned resize nor a needed growth, of another family even,
/// creates anything while a planned step's old pool is on the device.
#[test]
fn a_step_creates_nothing_until_the_last_ones_old_pool_has_dropped() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH resize order") else {
        return;
    };
    for needed in [false, true] {
        let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
        // Every family, then the dense ones alone.
        shrink_to(&mut level, 5, 2);
        assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
        assert_eq!(level.shape(), brick_layers(5));
        let rows = level.sparse_capacity(27);
        shrink_to(&mut level, 4, 2);
        level.step_until("the shrink swapped", |level, _| {
            level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Retiring)
        });
        assert_eq!(level.shape(), brick_layers(4));
        let dropped = hold_dense_retirement(&mut level.f);

        // What comes next changes the sparse families alone.
        if needed {
            level.want(0);
            level.want(1);
        } else {
            let bound = level.window_of(4 * BRICK * 100 / 125, 6);
            let resize = ShPoolResize::Regrow(bound);
            level.f.state.ask_pool_resize(resize).unwrap();
        }
        for _ in 0..16 {
            level.step();
        }
        assert_eq!(level.created().len(), 2, "needed: {needed}");
        assert!(level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Retiring));

        dropped.store(true, Ordering::Release);
        level.step_until("the next step ended", |level, _| {
            level.sparse_capacity(27).0 > rows.0 && level.step_now().is_none()
        });
        assert_eq!(level.created().len(), 3);
        assert_eq!(level.shape(), brick_layers(4));
        if needed {
            level.step_until_sampled(1);
        }
    }
    eprintln!("[ShResize] steps took turns; ran on GPU");
}

/// From one compiled size to another, and an ask the pool already meets.
#[test]
fn a_shrink_never_enlarges_and_a_regrow_never_reduces() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH resize direction") else {
        return;
    };
    let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
    shrink(&mut level, 3);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(3));
    regrow(&mut level, 4);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(4));
    let sparse = level.sparse_capacity(27);
    shrink(&mut level, 5);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    regrow(&mut level, 2);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(4));
    assert_eq!(level.sparse_capacity(27), sparse);
    assert_eq!(level.created().len(), 2, "neither made anything");
    eprintln!("[ShResize] resizes kept their direction; ran on GPU");
}

/// What a step says it adds and frees, before it creates anything, is what
/// its generation then takes; only a shrink adds its moves' scratch.
#[test]
fn a_step_says_what_it_costs_before_it_creates_anything() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH resize price") else {
        return;
    };
    let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
    level.f.state.permit_pool_resize(false);
    let bytes = |level: &Level| level.f.state.gpu.as_ref().unwrap().active_capacity_bytes;
    let mut last_freed = None;
    for (kind, layers) in [
        (ShPoolStepKind::Shrink, 2),
        (ShPoolStepKind::Regrow, 5),
        (ShPoolStepKind::Shrink, 3),
    ] {
        if kind == ShPoolStepKind::Shrink {
            shrink(&mut level, layers);
        } else {
            regrow(&mut level, layers);
        }
        level.step();
        let said: ShPoolStep = level.step_now().expect("it waits for the caller");
        assert_eq!((said.kind, said.stage), (kind, ShPoolStepStage::Waiting));
        let created = level.created().len();
        let before = bytes(&level);

        level.f.state.permit_pool_resize(true);
        level.step_until("the step copies", |level, _| {
            level.stands_in(kind, ShPoolStepStage::Copying)
        });
        let copying = level.step_now().unwrap();
        assert_eq!(copying.added_bytes, said.added_bytes);
        assert_eq!(copying.freed_bytes, said.freed_bytes);
        assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
        level.f.state.permit_pool_resize(false);

        let generation = level.created()[created];
        let scratch = said.added_bytes - generation;
        assert_eq!(scratch > 0, kind == ShPoolStepKind::Shrink, "{kind:?}");
        assert_eq!(
            i128::from(bytes(&level)) - i128::from(before),
            i128::from(said.added_bytes) - i128::from(said.freed_bytes),
            "{kind:?}: the live pool changed by what the step said"
        );
        // The pool a step lets go of is the one the last step made.
        if let Some(last) = last_freed {
            assert_eq!(said.freed_bytes - scratch, last);
        }
        last_freed = Some(generation);
    }
    eprintln!("[ShResize] every step cost what it said; ran on GPU");
}

/// Demand past a shrink's size, arising as it copies, is a counted miss until
/// the swap, then asks today's growth: with one warning, ahead of a regrow
/// that was asked for first.
#[test]
fn a_need_arising_mid_shrink_waits_its_turn_then_goes_before_a_waiting_resize() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH need during a shrink") else {
        return;
    };
    let capture = LogCapture::start();
    let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
    level.f.state.growth.slice_bound = (1, 1, 4096);
    shrink(&mut level, 2);
    level.step_until("the shrink copies", |level, _| {
        level.f.state.growth.is_spreading()
    });
    regrow(&mut level, 6);
    level.want(0);
    let mut waited = 0;
    level.step_until("the shrink swapped", |level, outcome| {
        assert!(outcome.placed.is_empty() && outcome.refused.is_empty());
        assert!(!outcome.pool_held, "nothing sizes before the swap");
        if !outcome.waiting.is_empty() {
            waited += 1;
        }
        level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Retiring)
    });
    assert!(waited > 1, "it waits each drain: {waited}");
    capture.assert_not_logged(log::Level::Warn, OUTGREW);

    let mut kinds = vec![ShPoolStepKind::Shrink];
    level.step_until("the regrow ended", |level, _| {
        if let Some(step) = level.step_now().filter(|step| {
            matches!(
                step.stage,
                ShPoolStepStage::Copying | ShPoolStepStage::Retiring
            )
        }) && kinds.last() != Some(&step.kind)
        {
            kinds.push(step.kind);
            if step.kind == ShPoolStepKind::Regrow {
                let installed = &level.f.state.installed;
                assert!(installed.contains_key(&0), "the need placed first");
            }
        }
        level.shape() == brick_layers(6) && level.step_now().is_none()
    });
    assert_eq!(
        kinds,
        [
            ShPoolStepKind::Shrink,
            ShPoolStepKind::Need,
            ShPoolStepKind::Regrow
        ]
    );
    capture.assert_logged_once(log::Level::Warn, OUTGREW);
    level.assert_one_owner();
    eprintln!("[ShResize] a need waited its turn, then went first; ran on GPU");
}

/// Demand a shrink kept out places once it ends, before the shrink asked for
/// again at once caps the pool.
#[test]
fn mandatory_work_a_shrink_kept_out_places_before_the_next_one_begins() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH need between shrinks") else {
        return;
    };
    let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
    // One brick's room for two: it cannot fit.
    shrink(&mut level, 1);
    level.step_until("the shrink caps the pool", |level, _| {
        level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Clearing)
    });
    level.want(0);
    level.want(1);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::DoesNotFit);
    let kept_out: Vec<u32> = [0, 1]
        .into_iter()
        .filter(|id| !level.f.state.installed.contains_key(id))
        .collect();
    assert!(!kept_out.is_empty());
    shrink(&mut level, 1);
    level.step_until("the next shrink began", |level, _| {
        level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Clearing)
    });
    for id in kept_out {
        assert!(level.f.state.installed.contains_key(&id), "{id} waits on");
    }
    eprintln!("[ShResize] a need placed between two shrinks; ran on GPU");
}

/// A shrink the caller refuses, clear and holding its cap, gives way to work
/// that needs the room it capped, and goes back to waiting.
#[test]
fn a_refused_shrink_gives_way_to_mandatory_work_it_kept_out() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH shrink gives way") else {
        return;
    };
    let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
    shrink(&mut level, 2);
    level.step_until("the pool is clear", |level, _| {
        level.f.state.growth.is_creating()
    });
    level.f.state.permit_pool_resize(false);
    level.want(0);
    level.step_until_sampled(0);
    assert_eq!(level.shape(), brick_layers(6), "the live pool had room");
    assert!(level.created().is_empty());
    assert!(level.stands_in(ShPoolStepKind::Shrink, ShPoolStepStage::Waiting));

    // Demand falls and the caller permits: the same ask runs.
    level.leave(0);
    level.f.state.permit_pool_resize(true);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape(), brick_layers(2));
    eprintln!("[ShResize] a refused shrink gave way; ran on GPU");
}

/// A growth made to wait: sized once, nothing created, no hold, what fits
/// installs meanwhile, one warning, and it starts once permitted.
#[test]
fn a_growth_the_caller_refuses_waits_sized_while_what_fits_installs() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH growth permission") else {
        return;
    };
    let capture = LogCapture::start();
    let mut level = six_bricks(&device, &raw, 3, &[0]);
    level.f.state.permit_pool_growth(false);
    for cluster in [1, 2, 3] {
        level.want(cluster);
    }
    let mut holds = 0;
    let mut was_held = false;
    level.step_until("the growth is sized", |level, outcome| {
        holds += usize::from(outcome.pool_held && !was_held);
        was_held = outcome.pool_held;
        level.stands_in(ShPoolStepKind::Need, ShPoolStepStage::Waiting)
    });
    let said = level.step_now().unwrap();
    // Room below the live size opens, and an install takes it.
    level.leave(2);
    for _ in 0..12 {
        let outcome = level.step();
        assert!(!outcome.pool_held, "waiting for the caller holds nothing");
        assert!(outcome.refused.is_empty() && outcome.growth_refused.is_empty());
    }
    level.want(2);
    for _ in 0..12 {
        assert!(!level.step().pool_held);
    }
    assert_eq!(holds, 1, "one ask, one size");
    assert!(level.created().is_empty());
    assert_eq!(level.shape(), brick_layers(3));
    assert_eq!(
        level.f.state.sampleable.len(),
        3,
        "what fits places while the growth waits"
    );
    capture.assert_not_logged(log::Level::Warn, OUTGREW);
    assert_eq!(level.step_now(), Some(said));

    level.f.state.permit_pool_growth(true);
    for cluster in [1, 2, 3] {
        level.step_until_sampled(cluster);
    }
    assert!(level.shape().layers >= 4);
    assert_eq!(level.created(), [said.added_bytes]);
    capture.assert_logged_once(log::Level::Warn, OUTGREW);
    eprintln!("[ShResize] a refused growth waited without a hold; ran on GPU");
}

/// A pool that stands below its level's bound on purpose grows back quietly;
/// past the bound its caller expects, or with none, a growth warns.
#[test]
fn a_growth_within_the_size_its_caller_expects_warns_nothing() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH expected growth") else {
        return;
    };
    for (expected, warns) in [(Some(5), false), (Some(3), true), (None, true)] {
        let capture = LogCapture::start();
        let mut level = six_bricks(&device, &raw, 2, &[0, 1]);
        let bound = expected.map(|layers| level.window(layers));
        level.f.state.expect_pool_growth_within(bound).unwrap();
        level.want(2);
        level.want(3);
        level.step_until_sampled(3);
        assert!(level.shape().layers >= 4);
        if warns {
            capture.assert_logged_once(log::Level::Warn, OUTGREW);
        } else {
            capture.assert_not_logged(log::Level::Warn, "mandatory demand outgrew");
        }
    }
    eprintln!("[ShResize] a growth within its expected size was quiet; ran on GPU");
}

/// A new session on the same pool: the shrink under way stops with what it
/// made, and the ask still stands.
#[test]
fn a_resize_a_session_reset_stops_runs_again_in_the_next_session() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH resize across a reset") else {
        return;
    };
    let phases: [fn(&Level) -> bool; 2] = [
        |level| moved(level) > 0,
        |level| level.f.state.growth.is_spreading(),
    ];
    for reached in phases {
        let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
        level.f.state.growth.slice_bound = (1, 1, 4096);
        shrink(&mut level, 2);
        level.step_until("the shrink is under way", |level, _| reached(level));
        let asked = level.f.state.asked_pool_resize().cloned();
        let generation = level.f.state.generation + 1;
        let content_tag = level.f.state.content_tag;
        level
            .f
            .state
            .drain(
                &device,
                &level.queue,
                &mut level.f.sh,
                &level.f.weights,
                ShDrainBatch {
                    generation,
                    content_tag,
                    target_reset: Some(vec![0]),
                    ..ShDrainBatch::default()
                },
            )
            .unwrap();
        assert!(level.f.state.gpu.as_ref().unwrap().spread.is_none());
        assert_eq!(level.shape(), brick_layers(6));
        assert_eq!(level.f.state.asked_pool_resize().cloned(), asked);
        level.want(4);
        level.want(5);
        assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
        assert_eq!(level.shape(), brick_layers(2));
        for cluster in [4, 5] {
            level.step_until_sampled(cluster);
        }
        level.assert_one_owner();
    }
    eprintln!("[ShResize] a reset kept the ask and dropped the step; ran on GPU");
}

/// A bound that leaves out a family the level streams names no pool of it.
#[test]
fn a_bound_of_other_families_is_refused_and_the_standing_ask_kept() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH resize bound") else {
        return;
    };
    let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
    shrink(&mut level, 2);
    let asked = level.f.state.asked_pool_resize().cloned();
    let mut short = level.window(3);
    short.sparse.remove(&27);
    assert!(
        level
            .f
            .state
            .ask_pool_resize(ShPoolResize::Shrink(short))
            .is_err()
    );
    assert_eq!(level.f.state.asked_pool_resize().cloned(), asked);
    assert_eq!(level.step_to_end(), ShPoolResizeEnd::Done);
    assert_eq!(level.shape().slots, 2 * BRICK);
    eprintln!("[ShResize] a foreign bound was refused; ran on GPU");
}

/// Through a whole shrink with clusters coming and going, what is raised while
/// another level waits on it: its own requests and those ahead of them, and,
/// where it waits on a landing that is not its own, up to that one. What is
/// asked behind them never is, nor anything once the wait ends.
#[test]
fn an_awaited_shrink_raises_its_own_requests_and_only_what_they_follow() {
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip("SH awaited requests") else {
        return;
    };
    let (mut left_behind, mut for_old_pool) = (0, 0);
    // Each beat puts the coming and going at other points of the shrink.
    for beat in 0..4 {
        let mut level = six_bricks(&device, &raw, 6, &[4, 5]);
        level.f.state.growth.slice_bound = (1, 1, 4096);
        level.want(0);
        level.step();
        shrink(&mut level, 4);
        level.want(1);
        level.step();
        // Its first move follows the install asked before it, not the one
        // after.
        level.f.state.await_resize(true);
        let out = level.f.state.raised_requests();
        assert_eq!(out.first(), Some(&(false, true)), "{out:?}");
        assert_eq!(out.last(), Some(&(false, false)), "{out:?}");

        let mut frame = beat;
        level.step_until("the shrink ended", |level, _| {
            level.f.state.await_resize(true);
            let out = level.f.state.raised_requests();
            let raised = out.iter().take_while(|(_, raised)| *raised).count();
            assert!(out[raised..].iter().all(|(_, raised)| !raised), "{out:?}");
            if let Some(last) = out.iter().rposition(|(own, _)| *own) {
                assert_eq!(raised, last + 1, "{out:?}");
                left_behind += usize::from(raised < out.len());
            } else if level.f.state.growth.retirement_pending() {
                assert!(raised > 0, "{out:?}");
                for_old_pool += 1;
            }
            level.f.state.await_resize(false);
            let out = level.f.state.raised_requests();
            assert!(out.iter().all(|(_, raised)| !raised), "{out:?}");
            frame += 1;
            match frame % 4 {
                0 => level.want(1),
                2 => level.leave(1),
                _ => {}
            }
            level.f.state.take_pool_resize_end().is_some()
        });
    }
    assert!(left_behind > 0 && for_old_pool > 0);
    eprintln!("[ShResize] an awaited shrink raised only its own; ran on GPU");
}
