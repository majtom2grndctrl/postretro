//! The compose planner's cost: rows touched a frame, on a level of a million.
//! See: context/lib/rendering_pipeline.md §4 "Sampled-row compose"

use postretro_render_cpu::frame_uniforms::LightTermMask;

use super::compose_plan::{
    ComposeControlSnapshot, ComposeFramePlan, ComposePass, ComposePlannerFrame, PassMembership,
    RowMembership, StreamedComposePlanner,
};
use super::light_rows::{DirectLightRows, NO_LIGHT_ROWS};
use super::{AnimatedDirectShDebugOverride, DirectShDebugOverride};

const PASSES: [ComposePass; 3] = [
    ComposePass::Indirect,
    ComposePass::StaticDirect,
    ComposePass::AnimatedDirect,
];

const CONTRIBUTES: PassMembership = PassMembership {
    resident: true,
    contributing: true,
};

/// A row resident in every pass, whose lights' curves reach two.
const EVERYTHING: RowMembership = RowMembership {
    indirect: CONTRIBUTES,
    static_direct: PassMembership {
        resident: true,
        contributing: false,
    },
    animated_direct: CONTRIBUTES,
};

fn controls() -> ComposeControlSnapshot {
    ComposeControlSnapshot {
        light_term_mask: LightTermMask::ALL,
        promotion_override: DirectShDebugOverride::default(),
        animated_override: AnimatedDirectShDebugOverride::default(),
    }
}

fn scaling_frame<'a>(
    membership_changes: &'a [(u32, RowMembership)],
    gated_rows: &'a [u32],
    static_weights: &'a [f32],
    animated_weights: &'a [f32],
) -> ComposePlannerFrame<'a> {
    ComposePlannerFrame {
        records_compose: true,
        force_full_resident: false,
        gated_rows,
        membership_changes,
        indirect_active: true,
        animated_direct_active: true,
        effective_static_weights: static_weights,
        effective_animated_weights: animated_weights,
        light_rows: &NO_LIGHT_ROWS,
        mover_changes: &[],
        mover_rows: &crate::render::mover_channel::NO_MOVER_ROWS,
        deferred: None,
        pending_only: false,
        controls: controls(),
    }
}

/// Commits only the passes the renderer would encode.
fn commit_encoded(planner: &mut StreamedComposePlanner, plan: &ComposeFramePlan) {
    for pass in plan.ordered() {
        if !pass.rows().is_empty() {
            planner.commit_pass(pass);
        }
    }
}

#[test]
fn control_repair_on_empty_pass_does_not_rescan_every_frame() {
    const ROWS: u32 = 1_000_000;
    let mut planner = StreamedComposePlanner::with_row_capacity(ROWS as usize);
    // Neither direct pass has resident rows, as on a level without
    // direct SH.
    let indirect_only = RowMembership {
        indirect: CONTRIBUTES,
        ..RowMembership::default()
    };
    let resident: Vec<u32> = (0..1_000).map(|index| index * 997).collect();
    let install: Vec<(u32, RowMembership)> =
        resident.iter().map(|&row| (row, indirect_only)).collect();
    let gated: Vec<u32> = resident.iter().copied().step_by(10).collect();
    let static_weights = [0.0];
    let animated_weights = [1.0];
    let mut plan = ComposeFramePlan::default();
    planner.plan_frame_into(
        scaling_frame(&install, &[], &static_weights, &animated_weights),
        &mut plan,
    );
    commit_encoded(&mut planner, &plan);

    fn changed_frame<'a>(
        gated_rows: &'a [u32],
        static_weights: &'a [f32],
        animated_weights: &'a [f32],
    ) -> ComposePlannerFrame<'a> {
        let mut frame = scaling_frame(&[], gated_rows, static_weights, animated_weights);
        frame.controls.light_term_mask = LightTermMask::AMBIENT_FLOOR;
        frame
    }
    planner.plan_frame_into(
        changed_frame(&gated, &static_weights, &animated_weights),
        &mut plan,
    );
    assert_eq!(plan.indirect.rows(), resident.as_slice());
    for pass in [&plan.static_direct, &plan.animated_direct] {
        assert!(pass.full_repair());
        assert!(pass.rows().is_empty());
    }
    commit_encoded(&mut planner, &plan);

    for frame_index in 0..8 {
        planner.reset_visited_for_test();
        planner.plan_frame_into(
            changed_frame(&gated, &static_weights, &animated_weights),
            &mut plan,
        );
        commit_encoded(&mut planner, &plan);
        assert!(plan.ordered().iter().all(|pass| !pass.full_repair()));
        assert_eq!(plan.indirect.rows(), gated.as_slice());
        let bound = 3 * 4 * gated.len();
        let visited = planner.visited_for_test();
        assert!(
            visited <= bound,
            "frame {frame_index} touched {visited} rows; bound {bound}"
        );
    }
}

#[test]
fn per_frame_planning_scales_with_gated_and_pending_rows() {
    const ROWS: u32 = 1_000_000;
    let mut planner = StreamedComposePlanner::with_row_capacity(ROWS as usize);
    let install: Vec<(u32, RowMembership)> = (0..ROWS).map(|row| (row, EVERYTHING)).collect();
    let gated: Vec<u32> = (0..100).map(|index| 5_000 + index * 9_973).collect();
    let static_weights = [0.0];
    let animated_weights = [1.0];
    let mut plan = ComposeFramePlan::default();
    // Level-load residency: a one-time O(resident) membership install.
    planner.plan_frame_into(
        scaling_frame(&install, &[], &static_weights, &animated_weights),
        &mut plan,
    );
    commit_encoded(&mut planner, &plan);
    assert_eq!(planner.lagging_rows(ComposePass::Indirect), ROWS as usize);

    for frame_index in 0..16u32 {
        // A streaming drain adds a couple of pending rows per frame.
        let pending = [frame_index * 31, frame_index * 31 + 1];
        for pass in PASSES {
            planner.mark_residency_rows(pass, pending);
        }
        planner.reset_visited_for_test();
        planner.plan_frame_into(
            scaling_frame(&[], &gated, &static_weights, &animated_weights),
            &mut plan,
        );
        commit_encoded(&mut planner, &plan);
        let bound = 3 * 4 * (gated.len() + pending.len());
        let visited = planner.visited_for_test();
        assert!(
            visited <= bound,
            "frame {frame_index} touched {visited} rows; bound {bound}"
        );
        assert_eq!(plan.indirect.rows().len(), gated.len() + pending.len());
        assert_eq!(
            plan.animated_direct.rows().len(),
            gated.len() + pending.len()
        );
        assert_eq!(plan.static_direct.rows(), pending.as_slice());
        assert_eq!(
            planner.lagging_rows(ComposePass::Indirect),
            ROWS as usize - gated.len() - pending.len()
        );
    }
}

/// A fading light touches its own rows, however many the level holds, and a
/// frame no weight moves on touches none.
#[test]
fn a_moved_weight_touches_only_its_lights_rows() {
    const ROWS: u32 = 1_000_000;
    let mut planner = StreamedComposePlanner::with_row_capacity(ROWS as usize);
    let install: Vec<(u32, RowMembership)> = (0..ROWS).map(|row| (row, EVERYTHING)).collect();
    // Light 0 names a row in 25,000, and light 1 every other.
    let lights: Vec<Vec<u32>> = (0..ROWS)
        .map(|row| vec![u32::from(!row.is_multiple_of(25_000))])
        .collect();
    let light_rows = DirectLightRows::of_row_lights(&lights, &[]);
    let rows: Vec<u32> = (0..ROWS).step_by(25_000).collect();
    let mut plan = ComposeFramePlan::default();
    let mut frame = |weight: f32, installed: &[(u32, RowMembership)]| {
        planner.reset_visited_for_test();
        planner.plan_frame_into(
            ComposePlannerFrame {
                indirect_active: false,
                animated_direct_active: false,
                light_rows: &light_rows,
                ..scaling_frame(installed, &rows, &[weight, 0.0], &[])
            },
            &mut plan,
        );
        commit_encoded(&mut planner, &plan);
        let planned = plan.ordered().map(|pass| pass.rows().to_vec());
        (planner.visited_for_test(), planned)
    };
    frame(0.0, &install);

    // Three passes read the gate once each, moved weight or not.
    let gate_reads = 3 * rows.len();
    for step in 1..=18 {
        let (visited, planned) = frame(step as f32 / 18.0, &[]);
        assert_eq!(planned, [vec![], rows.clone(), rows.clone()]);
        // Marked and committed in Pass A; retained, planned and committed as
        // pending work in Pass B.
        let light_reads = 6 * rows.len();
        assert!(
            visited <= gate_reads + light_reads,
            "step {step} touched {visited} rows"
        );
    }
    let (visited, planned) = frame(1.0, &[]);
    assert_eq!(planned, [[0u32; 0]; 3]);
    // Pass B's committed pending list is dropped on the next frame.
    assert!(visited <= gate_reads + rows.len(), "{visited}");
    assert_eq!(frame(1.0, &[]).0, gate_reads);
}
