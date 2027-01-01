//! The compose planner's triggers, retries and gate, a scripted frame each.
//! See: context/lib/rendering_pipeline.md §4 "Sampled-row compose"

use std::collections::BTreeSet;

use postretro_render_cpu::frame_uniforms::LightTermMask;
use proptest::prelude::*;

use super::compose_plan::{
    ComposeControlSnapshot, ComposeFramePlan, ComposePass, ComposePassPlan, ComposePlannerFrame,
    PassMembership, RowMembership, StreamedComposePlanner,
};
use super::light_rows::DirectLightRows;
use super::{AnimatedDirectShDebugOverride, DirectShDebugOverride};

fn list(rows: &[u32]) -> Vec<u32> {
    rows.to_vec()
}

fn controls() -> ComposeControlSnapshot {
    ComposeControlSnapshot {
        light_term_mask: LightTermMask::ALL,
        promotion_override: DirectShDebugOverride::default(),
        animated_override: AnimatedDirectShDebugOverride::default(),
    }
}

struct Fixture {
    gated: Vec<u32>,
    indirect_resident: Vec<u32>,
    indirect_contributing: Vec<u32>,
    static_resident: Vec<u32>,
    animated_resident: Vec<u32>,
    animated_contributing: Vec<u32>,
    static_weights: Vec<f32>,
    animated_weights: Vec<f32>,
    light_rows: DirectLightRows,
    membership: Vec<(u32, RowMembership)>,
}

/// Row space for these fixtures; membership is re-observed for every row
/// each frame, which the planner treats idempotently.
const FIXTURE_ROWS: u32 = 64;

/// Each of `rows` naming every one of `lights`, in both direct passes.
fn named(rows: &[u32], lights: &[u32]) -> DirectLightRows {
    let rows: Vec<Vec<u32>> = (0..FIXTURE_ROWS)
        .map(|row| {
            if rows.contains(&row) {
                lights.to_vec()
            } else {
                Vec::new()
            }
        })
        .collect();
    DirectLightRows::of_row_lights(&rows, &rows)
}

fn planner() -> StreamedComposePlanner {
    StreamedComposePlanner::with_row_capacity(FIXTURE_ROWS as usize)
}

impl Fixture {
    fn all(rows: &[u32]) -> Self {
        Self {
            gated: rows.to_vec(),
            indirect_resident: rows.to_vec(),
            indirect_contributing: rows.to_vec(),
            static_resident: rows.to_vec(),
            animated_resident: rows.to_vec(),
            animated_contributing: rows.to_vec(),
            static_weights: vec![0.0],
            animated_weights: vec![1.0],
            light_rows: named(rows, &[0]),
            membership: Vec::new(),
        }
    }

    fn frame(
        &mut self,
        records_compose: bool,
        indirect: bool,
        animated: bool,
    ) -> ComposePlannerFrame<'_> {
        let has = |rows: &[u32], row: u32| rows.contains(&row);
        self.membership = (0..FIXTURE_ROWS)
            .map(|row| {
                (
                    row,
                    RowMembership {
                        indirect: PassMembership {
                            resident: has(&self.indirect_resident, row),
                            contributing: has(&self.indirect_contributing, row),
                        },
                        static_direct: PassMembership {
                            resident: has(&self.static_resident, row),
                            contributing: false,
                        },
                        animated_direct: PassMembership {
                            resident: has(&self.animated_resident, row),
                            contributing: has(&self.animated_contributing, row),
                        },
                    },
                )
            })
            .collect();
        ComposePlannerFrame {
            records_compose,
            force_full_resident: false,
            gated_rows: &self.gated,
            membership_changes: &self.membership,
            indirect_active: indirect,
            animated_direct_active: animated,
            effective_static_weights: &self.static_weights,
            effective_animated_weights: &self.animated_weights,
            light_rows: &self.light_rows,
            mover_changes: &[],
            mover_rows: &crate::render::mover_channel::NO_MOVER_ROWS,
            controls: controls(),
            deferred: None,
            pending_only: false,
        }
    }
}

fn commit_all(planner: &mut StreamedComposePlanner, plan: &ComposeFramePlan) {
    for pass in plan.ordered() {
        planner.commit_pass(pass);
    }
}

#[test]
fn trigger_selects_only_gated_contributing_rows_per_pass() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[1, 2, 3, 4]);
    fixture.gated = list(&[1, 2, 4]);
    fixture.indirect_contributing = list(&[2, 3]);
    fixture.animated_contributing = list(&[1, 3]);

    let plan = planner.plan_frame(fixture.frame(true, true, true));
    assert_eq!(plan.indirect.rows(), &[2]);
    assert!(plan.static_direct.rows().is_empty());
    assert_eq!(plan.animated_direct.rows(), &[1]);
}

#[test]
fn idle_plan_contains_only_pending_residency_rows() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[1, 2, 3]);
    planner.mark_residency_rows(ComposePass::Indirect, [2]);
    planner.mark_residency_rows(ComposePass::StaticDirect, [3]);

    let plan = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(plan.indirect.rows(), &[2]);
    assert_eq!(plan.static_direct.rows(), &[3]);
    assert_eq!(plan.animated_direct.rows(), &[3]);
}

#[test]
fn effective_uploaded_promotion_weights_drive_static_trigger() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[4]);
    let initial = planner.plan_frame(fixture.frame(true, false, false));
    commit_all(&mut planner, &initial);

    // Requested promotion may have changed elsewhere, but the planner
    // sees only the post-cache-zeroed value actually uploaded.
    let unchanged = planner.plan_frame(fixture.frame(true, false, false));
    assert!(unchanged.static_direct.rows().is_empty());
    fixture.static_weights[0] = 0.5;
    let changed = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(changed.static_direct.rows(), &[4]);
    assert_eq!(changed.animated_direct.rows(), &[4]);
}

#[test]
fn effective_uploaded_animated_weights_drive_only_pass_b() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[4]);
    let initial = planner.plan_frame(fixture.frame(true, false, false));
    commit_all(&mut planner, &initial);

    fixture.animated_weights[0] = 0.5;
    let changed = planner.plan_frame(fixture.frame(true, false, false));
    assert!(changed.static_direct.rows().is_empty());
    assert_eq!(changed.animated_direct.rows(), &[4]);
}

/// Eight rows of three lights, two sharing row 3.
///
/// | light | static rows | animated rows |
/// |-------|-------------|---------------|
/// | 0     | 0, 1, 3     | 5             |
/// | 1     | 2, 3        | 4, 6          |
/// | 2     | 7           | 0             |
fn three_lights() -> Fixture {
    let mut fixture = Fixture::all(&[0, 1, 2, 3, 4, 5, 6, 7]);
    let lists = |rows: [&[u32]; 8]| rows.map(<[u32]>::to_vec);
    fixture.light_rows = DirectLightRows::of_row_lights(
        &lists([&[0], &[0], &[1], &[0, 1], &[], &[], &[], &[2]]),
        &lists([&[2], &[], &[], &[], &[1], &[0], &[1], &[]]),
    );
    fixture.static_weights = vec![0.0; 3];
    fixture.animated_weights = vec![1.0; 3];
    fixture
}

fn planned(plan: &ComposeFramePlan) -> [Vec<u32>; 3] {
    plan.ordered().map(|pass| pass.rows().to_vec())
}

#[test]
fn a_moved_weight_plans_only_the_direct_rows_naming_its_light() {
    let mut planner = planner();
    let mut fixture = three_lights();
    let first = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(
        planned(&first),
        [[0u32; 0]; 3],
        "the first weights are the baseline"
    );

    fixture.static_weights[1] = 0.5;
    let plan = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(planned(&plan), [vec![], vec![2, 3], vec![2, 3]]);
    commit_all(&mut planner, &plan);

    fixture.animated_weights[1] = 0.5;
    let plan = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(planned(&plan), [vec![], vec![], vec![4, 6]]);
    commit_all(&mut planner, &plan);

    // Two lights of both kinds on one frame.
    fixture.static_weights[0] = 0.25;
    fixture.static_weights[2] = 0.25;
    fixture.animated_weights[0] = 0.0;
    let plan = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(
        planned(&plan),
        [vec![], vec![0, 1, 3, 7], vec![0, 1, 3, 5, 7]]
    );
}

#[test]
fn a_fade_plans_its_lights_rows_each_frame_and_no_others() {
    let mut planner = planner();
    let mut fixture = three_lights();
    planner.plan_frame(fixture.frame(true, false, false));
    for step in 1..=18 {
        fixture.static_weights[0] = step as f32 / 18.0;
        let plan = planner.plan_frame(fixture.frame(true, false, false));
        let rows = vec![0, 1, 3];
        assert_eq!(planned(&plan), [vec![], rows.clone(), rows], "step {step}");
        commit_all(&mut planner, &plan);
    }
    let settled = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(planned(&settled), [[0u32; 0]; 3]);
}

/// The light moves on frames that compose nothing for its rows: one that
/// records no compose, one of a held level, and one whose gate misses them.
/// The first frame that samples the rows composes them.
#[test]
fn a_weight_moved_where_no_row_composes_is_owed_to_the_frame_that_samples_it() {
    for unseen in 0..3 {
        let mut planner = planner();
        let mut fixture = three_lights();
        planner.plan_frame(fixture.frame(true, false, false));

        fixture.static_weights[1] = 0.5;
        if unseen == 2 {
            fixture.gated.clear();
        }
        let mut frame = fixture.frame(unseen != 0, false, false);
        frame.pending_only = unseen == 1;
        let plan = planner.plan_frame(frame);
        assert_eq!(planned(&plan), [[0u32; 0]; 3], "case {unseen}");
        assert_eq!(planner.lagging_rows(ComposePass::StaticDirect), 2);

        fixture.gated = (0..8).collect();
        let plan = planner.plan_frame(fixture.frame(true, false, false));
        assert_eq!(
            planned(&plan),
            [vec![], vec![2, 3], vec![2, 3]],
            "case {unseen}"
        );
    }
}

/// A row that is away when its light moves is not marked; it composes from
/// the weights of the frame its return is planned on, and follows the light
/// again afterwards.
#[test]
fn an_evicted_row_follows_its_light_again_once_it_returns() {
    let mut planner = planner();
    let mut fixture = three_lights();
    planner.plan_frame(fixture.frame(true, false, false));

    let here = fixture.static_resident.clone();
    let away: Vec<u32> = here.iter().copied().filter(|&row| row != 2).collect();
    fixture.static_resident = away.clone();
    fixture.animated_resident = away;
    fixture.static_weights[1] = 0.5;
    let plan = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(planned(&plan), [vec![], vec![3], vec![3]]);
    commit_all(&mut planner, &plan);

    fixture.static_resident = here.clone();
    fixture.animated_resident = here;
    planner.mark_residency_rows(ComposePass::StaticDirect, [2]);
    planner.mark_residency_rows(ComposePass::AnimatedDirect, [2]);
    let plan = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(planned(&plan), [vec![], vec![2], vec![2]]);
    commit_all(&mut planner, &plan);

    fixture.static_weights[1] = 0.75;
    let plan = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(planned(&plan), [vec![], vec![2, 3], vec![2, 3]]);
}

#[test]
fn direct_plan_splits_activity_and_follows_static_rewrite() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[7]);
    let initial = planner.plan_frame(fixture.frame(true, false, false));
    commit_all(&mut planner, &initial);

    let animated = planner.plan_frame(fixture.frame(true, false, true));
    assert!(animated.static_direct.rows().is_empty());
    assert_eq!(animated.animated_direct.rows(), &[7]);
    planner.commit_pass(&animated.animated_direct);

    fixture.static_weights[0] = 0.25;
    let promotion = planner.plan_frame(fixture.frame(true, false, true));
    assert_eq!(promotion.ordered()[1].pass(), ComposePass::StaticDirect);
    assert_eq!(promotion.ordered()[2].pass(), ComposePass::AnimatedDirect);
    assert_eq!(promotion.static_direct.rows(), &[7]);
    assert_eq!(promotion.animated_direct.rows(), &[7]);
}

#[test]
fn deactivation_tail_waits_for_next_recorded_compose() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[9]);
    let active = planner.plan_frame(fixture.frame(true, true, true));
    commit_all(&mut planner, &active);

    let skipped = planner.plan_frame(fixture.frame(false, false, false));
    assert!(skipped.indirect.rows().is_empty());
    assert!(skipped.animated_direct.rows().is_empty());
    let tail = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(tail.indirect.rows(), &[9]);
    assert_eq!(tail.animated_direct.rows(), &[9]);
    planner.commit_pass(&tail.indirect);
    planner.commit_pass(&tail.animated_direct);
    assert!(
        planner
            .plan_frame(fixture.frame(true, false, false))
            .indirect
            .rows()
            .is_empty()
    );
}

#[test]
fn mask_or_override_change_forces_all_passes_in_order() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[1, 2]);
    let initial = planner.plan_frame(fixture.frame(true, false, false));
    commit_all(&mut planner, &initial);

    let mut frame = fixture.frame(true, false, false);
    frame.controls.promotion_override.enabled = true;
    let plan = planner.plan_frame(frame);
    assert_eq!(
        plan.ordered().map(ComposePassPlan::pass),
        [
            ComposePass::Indirect,
            ComposePass::StaticDirect,
            ComposePass::AnimatedDirect,
        ]
    );
    for pass in plan.ordered() {
        assert_eq!(pass.rows(), &[1, 2]);
    }
}

#[test]
fn control_change_bypasses_partial_or_empty_gate_until_committed() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[1, 2, 3]);
    let initial = planner.plan_frame(fixture.frame(true, false, false));
    commit_all(&mut planner, &initial);

    fixture.gated = list(&[2]);
    let mut changed = fixture.frame(true, false, false);
    changed.controls.light_term_mask = LightTermMask::AMBIENT_FLOOR;
    let partial = planner.plan_frame(changed);
    for pass in partial.ordered() {
        assert_eq!(pass.rows(), &[1, 2, 3]);
    }

    fixture.gated.clear();
    let mut retry = fixture.frame(true, false, false);
    retry.controls.light_term_mask = LightTermMask::AMBIENT_FLOOR;
    let empty_gate_retry = planner.plan_frame(retry);
    for pass in empty_gate_retry.ordered() {
        assert_eq!(pass.rows(), &[1, 2, 3]);
    }
    commit_all(&mut planner, &empty_gate_retry);
    fixture.gated = list(&[1, 2, 3]);
    let mut clean_frame = fixture.frame(true, false, false);
    clean_frame.controls.light_term_mask = LightTermMask::AMBIENT_FLOOR;
    let clean = planner.plan_frame(clean_frame);
    assert!(clean.ordered().iter().all(|plan| plan.rows().is_empty()));
}

#[test]
fn control_change_on_nonrecording_frame_repairs_full_resident_later() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[4, 5]);
    let initial = planner.plan_frame(fixture.frame(true, false, false));
    commit_all(&mut planner, &initial);
    fixture.gated.clear();

    let mut skipped = fixture.frame(false, false, false);
    skipped.controls.animated_override.enabled = true;
    assert!(
        planner
            .plan_frame(skipped)
            .ordered()
            .iter()
            .all(|plan| plan.rows().is_empty())
    );

    let mut recorded = fixture.frame(true, false, false);
    recorded.controls.animated_override.enabled = true;
    let repair = planner.plan_frame(recorded);
    for pass in repair.ordered() {
        assert_eq!(pass.rows(), &[4, 5]);
    }
}

#[test]
fn force_full_resident_plans_all_resident_rows() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[1, 2, 3]);
    fixture.gated = list(&[2]);
    let initial = planner.plan_frame(fixture.frame(true, false, false));
    commit_all(&mut planner, &initial);

    let mut frame = fixture.frame(true, false, false);
    frame.force_full_resident = true;
    let forced = planner.plan_frame(frame);
    for pass in forced.ordered() {
        assert_eq!(pass.rows(), &[1, 2, 3]);
    }
    commit_all(&mut planner, &forced);

    let mut next = fixture.frame(true, false, false);
    next.force_full_resident = true;
    let forced_again = planner.plan_frame(next);
    for pass in forced_again.ordered() {
        assert_eq!(pass.rows(), &[1, 2, 3]);
    }
}

#[test]
fn only_lagging_rows_compose_on_idle_reentry() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[1, 2]);
    fixture.gated = list(&[1]);
    let first = planner.plan_frame(fixture.frame(true, true, false));
    planner.commit_pass(&first.indirect);

    // Consume the deactivation tail for row 1 while row 2 remains out of
    // gate and therefore stale.
    let tail = planner.plan_frame(fixture.frame(true, false, false));
    planner.commit_pass(&tail.indirect);

    fixture.gated = list(&[2]);
    let reentry = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(reentry.indirect.rows(), &[2]);
    planner.commit_pass(&reentry.indirect);

    fixture.gated = list(&[1, 2]);
    assert!(
        planner
            .plan_frame(fixture.frame(true, false, false))
            .indirect
            .rows()
            .is_empty()
    );
}

#[test]
fn empty_contributing_gate_advances_generation_without_dispatch() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[5]);
    fixture.gated.clear();
    let empty = planner.plan_frame(fixture.frame(true, true, false));
    assert!(empty.indirect.rows().is_empty());
    assert_eq!(planner.lagging_rows(ComposePass::Indirect), 1);

    fixture.gated.push(5);
    assert_eq!(
        planner
            .plan_frame(fixture.frame(true, false, false))
            .indirect
            .rows(),
        &[5]
    );
}

#[test]
fn deactivation_outside_gate_is_repaired_on_reentry() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[6]);
    let active = planner.plan_frame(fixture.frame(true, true, false));
    planner.commit_pass(&active.indirect);
    fixture.gated.clear();
    assert!(
        planner
            .plan_frame(fixture.frame(true, false, false))
            .indirect
            .rows()
            .is_empty()
    );
    fixture.gated.push(6);
    assert_eq!(
        planner
            .plan_frame(fixture.frame(true, false, false))
            .indirect
            .rows(),
        &[6]
    );
}

#[test]
fn promotion_change_outside_gate_repairs_both_direct_passes() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[3]);
    let initial = planner.plan_frame(fixture.frame(true, false, false));
    commit_all(&mut planner, &initial);
    fixture.gated.clear();
    fixture.static_weights[0] = 0.75;
    let hidden = planner.plan_frame(fixture.frame(true, false, false));
    assert!(hidden.static_direct.rows().is_empty());
    fixture.gated.push(3);
    let reentry = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(reentry.static_direct.rows(), &[3]);
    assert_eq!(reentry.animated_direct.rows(), &[3]);
}

#[test]
fn camera_cut_rows_compose_before_sampling() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[11]);
    fixture.gated.clear();
    planner.plan_frame(fixture.frame(true, true, false));
    fixture.gated.push(11);
    let cut = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(cut.indirect.rows(), &[11]);
}

#[test]
fn eviction_and_generation_reset_preserve_lag_contract() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[1, 2]);
    fixture.gated.clear();
    planner.plan_frame(fixture.frame(true, true, false));
    fixture.indirect_resident.retain(|row| *row != 1);
    fixture.indirect_contributing.retain(|row| *row != 1);
    planner.mark_residency_rows(ComposePass::Indirect, [1, 2]);
    fixture.gated.push(2);
    let eviction = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(eviction.indirect.rows(), &[2]);

    planner.reset_generation();
    assert_eq!(planner.lagging_rows(ComposePass::Indirect), 0);
    assert!(
        planner
            .plan_frame(fixture.frame(true, false, false))
            .indirect
            .rows()
            .is_empty()
    );
}

#[test]
fn install_and_slot_reuse_bypass_gate_before_promotion() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[8]);
    fixture.gated.clear();
    planner.mark_residency_rows(ComposePass::Indirect, [8]);
    let install = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(install.indirect.rows(), &[8]);
    planner.commit_pass(&install.indirect);
    fixture.gated.push(8);
    assert!(
        planner
            .plan_frame(fixture.frame(true, false, false))
            .indirect
            .rows()
            .is_empty()
    );
}

#[test]
fn failed_encode_commits_no_compose_state() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[12]);
    planner.mark_residency_rows(ComposePass::Indirect, [12]);
    let failed = planner.plan_frame(fixture.frame(true, true, false));
    assert_eq!(failed.indirect.rows(), &[12]);
    // No commit: both pending residency and lag must retry even after the
    // activity trigger turns off.
    fixture.gated.clear();
    let retry = planner.plan_frame(fixture.frame(true, false, false));
    assert_eq!(retry.indirect.rows(), &[12]);
}

#[test]
fn failed_pass_b_retries_without_rewriting_committed_pass_a() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[13]);
    planner.plan_frame(fixture.frame(true, false, false));
    fixture.static_weights[0] = 0.5;
    let first = planner.plan_frame(fixture.frame(true, false, false));
    planner.commit_pass(&first.static_direct);
    // Pass B fails and is deliberately not committed.

    let retry = planner.plan_frame(fixture.frame(true, false, false));
    assert!(retry.static_direct.rows().is_empty());
    assert_eq!(retry.animated_direct.rows(), &[13]);
}

#[test]
fn failed_control_repair_pass_b_keeps_its_full_retry_only() {
    let mut planner = planner();
    let mut fixture = Fixture::all(&[13, 14]);
    let initial = planner.plan_frame(fixture.frame(true, false, false));
    commit_all(&mut planner, &initial);
    fixture.gated = list(&[13]);

    let mut changed = fixture.frame(true, false, false);
    changed.controls.promotion_override.enabled = true;
    let first = planner.plan_frame(changed);
    assert_eq!(first.static_direct.rows(), &[13, 14]);
    assert_eq!(first.animated_direct.rows(), &[13, 14]);
    planner.commit_pass(&first.static_direct);
    // Pass B fails and retains its independent full-repair latch.

    fixture.gated.clear();
    let mut retry_frame = fixture.frame(true, false, false);
    retry_frame.controls.promotion_override.enabled = true;
    let retry = planner.plan_frame(retry_frame);
    assert!(retry.static_direct.rows().is_empty());
    assert_eq!(retry.animated_direct.rows(), &[13, 14]);
}

#[test]
fn compose_planner_reuses_warmed_pass_vectors() {
    let rows = (0..64).collect::<Vec<_>>();
    let mut fixture = Fixture::all(&rows);
    let mut planner = planner();
    let mut plan = ComposeFramePlan::default();
    let mut first = fixture.frame(true, true, true);
    first.force_full_resident = true;
    planner.plan_frame_into(first, &mut plan);
    let warmed = plan.capacities();

    for _ in 0..32 {
        commit_all(&mut planner, &plan);
        let mut frame = fixture.frame(true, true, true);
        frame.force_full_resident = true;
        planner.plan_frame_into(frame, &mut plan);
        assert_eq!(plan.capacities(), warmed);
    }
}

proptest! {
    #[test]
    fn recorded_compose_clears_all_gated_lag(
        frames in prop::collection::vec(
            (
                any::<u16>(),
                any::<u16>(),
                any::<bool>(),
                any::<bool>(),
                any::<bool>(),
                any::<u8>(),
            ),
            1..32,
        ),
    ) {
        let rows: Vec<u32> = (0..16).collect();
        let mut fixture = Fixture::all(&rows);
        let mut planner = planner();
        let mut previous_resident: BTreeSet<u32> =
            fixture.indirect_resident.iter().copied().collect();

        for (gate_bits, resident_bits, records, indirect_active, animated_active, weight) in frames {
            let resident: BTreeSet<u32> = rows
                .iter()
                .copied()
                .filter(|row| resident_bits & (1u16 << row) != 0)
                .collect();
            let newly_resident: Vec<_> = resident.difference(&previous_resident).copied().collect();
            for pass in [ComposePass::Indirect, ComposePass::StaticDirect, ComposePass::AnimatedDirect] {
                planner.mark_residency_rows(pass, newly_resident.iter().copied());
            }
            previous_resident = resident.clone();
            fixture.indirect_resident = resident.iter().copied().collect();
            fixture.static_resident = resident.iter().copied().collect();
            fixture.animated_resident = resident.iter().copied().collect();
            fixture.indirect_contributing = resident.iter().copied().collect();
            fixture.animated_contributing = resident.iter().copied().collect();
            fixture.gated = rows
                .iter()
                .copied()
                .filter(|row| gate_bits & (1u16 << row) != 0)
                .collect();
            fixture.static_weights[0] = f32::from(weight) / 255.0;
            fixture.animated_weights[0] = 1.0 - fixture.static_weights[0];

            let plan = planner.plan_frame(fixture.frame(records, indirect_active, animated_active));
            if records {
                for (pass, pass_plan) in [
                    ComposePass::Indirect,
                    ComposePass::StaticDirect,
                    ComposePass::AnimatedDirect,
                ]
                .into_iter()
                .zip(plan.ordered())
                {
                    let resident = match pass {
                        ComposePass::Indirect => fixture.indirect_resident.as_slice(),
                        ComposePass::StaticDirect => fixture.static_resident.as_slice(),
                        ComposePass::AnimatedDirect => fixture.animated_resident.as_slice(),
                    };
                    prop_assert!(pass_plan.rows().windows(2).all(|rows| rows[0] < rows[1]));
                    prop_assert!(pass_plan
                        .rows()
                        .iter()
                        .all(|row| resident.binary_search(row).is_ok()));
                }
                commit_all(&mut planner, &plan);
                for pass in [ComposePass::Indirect, ComposePass::StaticDirect, ComposePass::AnimatedDirect] {
                    let resident = match pass {
                        ComposePass::Indirect => fixture.indirect_resident.as_slice(),
                        ComposePass::StaticDirect => fixture.static_resident.as_slice(),
                        ComposePass::AnimatedDirect => fixture.animated_resident.as_slice(),
                    };
                    let gated_resident: Vec<_> = fixture
                        .gated
                        .iter()
                        .copied()
                        .filter(|row| resident.binary_search(row).is_ok())
                        .collect();
                    let current = gated_resident.iter().all(|&row| {
                        planner.is_resident(pass, row) && !planner.is_stale(pass, row)
                    });
                    prop_assert!(current);
                }
            }
        }
    }
}
