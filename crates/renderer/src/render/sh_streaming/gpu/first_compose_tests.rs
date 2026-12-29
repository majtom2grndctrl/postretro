//! GPU proofs of a held level's compose: its rows compose on frames that do
//! not draw it, a cluster turns sampleable a drain after its own, and the
//! first frame that draws the level composes only what a light, a mover or
//! the light terms changed. In play a light whose promotion weight moves
//! recomposes its own rows, to what composing every row writes.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use std::collections::BTreeSet;

use postretro_level_format::mover_probe_channel::{MoverLightNamespace, MoverProbeChannelSection};
use postretro_level_format::sh_volume::AnimationDescriptor;

use super::mover_channel_tests::{channel, state as mover_at};
use super::pool_readback_test_support::read_pool;
use super::shared_storage_tests::gpu_sampled_words;
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::renderer_types::{PromotedBakedLightState, PromotedShadowPoolKind};
use crate::render::sh_indirection::decode_probe_indirection_word;
use crate::render::sh_streaming::compose_plan::ComposePass;
use crate::render::sh_streaming::{
    ANIMATED_DIRECT_DELTA_ID, DIRECT_DELTA_ID, HELD_ROW_PASSES_BESIDE, HELD_ROW_PASSES_LOADING,
};
use crate::render::uploads::stream_landing::LandingPolicy;
use postretro_level_loader::ShDrainOutcome;

/// f16 0.25 of base radiance and 0.125 a light's delta.
const FILL: PayloadFill = PayloadFill {
    atlas: 0x3400,
    sparse_tile: 0x3000,
};

const PASSES: [ComposePass; 3] = [
    ComposePass::Indirect,
    ComposePass::StaticDirect,
    ComposePass::AnimatedDirect,
];

/// One affinity row through every pass.
const ONE_ROW: usize = 3;

/// What every case of a test shares: a device and its compiled passes.
struct Gpu {
    fixtures: FixtureGpu,
    queue: wgpu::Queue,
}

/// A two-cluster set that composes every pass, held: cluster `n` holds
/// affinity row `n` alone.
struct Set {
    f: UploadOrderSh,
    device: GpuDevice,
    queue: UploadQueue,
    light: FrameLight,
}

impl Gpu {
    fn new(test: &str) -> Option<Self> {
        let GpuCtx { device, queue } = bc_gpu_or_skip(test)?;
        let fixtures = FixtureGpu::new(&device);
        Some(Self { fixtures, queue })
    }

    fn set(&self) -> Set {
        let light = FrameLight::overridden(LightTermMask::ALL, true);
        self.held(two_rows(), None, &[], light)
    }

    /// Row 0 also carries a light mover 7 closes, and both rows an animated
    /// baked light, `lit` by its curve or off.
    fn set_with_moving_light(&self, lit: bool) -> Set {
        let mut light = FrameLight::new(LightTermMask::ALL);
        light.movers = vec![mover_at(1.0)];
        self.held(two_rows(), Some(&channel()), &[lamp(lit)], light)
    }

    /// Three selected static lights and two lamps, none promoted: light 0
    /// reaches row 0, light 2 both rows, and light 1 row 1 through the mover
    /// channel alone, half closed there. Lamp `n` reaches row `n`.
    fn set_with_promotable_lights(&self, lit: bool) -> Set {
        let map = two_rows()
            .with_row_lights(DIRECT_DELTA_ID, &[&[0, 2], &[2]])
            .with_row_lights(ANIMATED_DIRECT_DELTA_ID, &[&[0], &[1]]);
        let mut gated = channel();
        gated.cells[0].cell = 1;
        gated.direct_records[0].namespace = MoverLightNamespace::StaticLight;
        gated.direct_records[0].light_index = 1;
        let mut light = FrameLight::new(LightTermMask::ALL);
        light.movers = vec![mover_at(0.5)];
        light.static_weights = vec![0.0; 3];
        light.animated_promotions = vec![PromotedBakedLightState::default(); 2];
        self.held(map, Some(&gated), &[lamp(lit), lamp(lit)], light)
    }

    fn held(
        &self,
        map: SyntheticMap,
        channel: Option<&MoverProbeChannelSection>,
        animations: &[AnimationDescriptor],
        light: FrameLight,
    ) -> Set {
        let (gpu, raw) = (&self.fixtures, &self.queue);
        let selected = light.static_weights.len();
        let mut f = UploadOrderSh::on(gpu, raw, 128, map, None, channel, animations, selected);
        f.payload_fill = FILL;
        f.state.targets.clear();
        f.state.hold_compose();
        f.state.frame_held();
        Set {
            f,
            device: gpu.device.clone(),
            queue: UploadQueue::new(&gpu.device, raw.clone(), true),
            light,
        }
    }
}

impl Set {
    /// [`Gpu::set`] for a test of one case.
    fn new(test: &str) -> Option<Self> {
        Gpu::new(test).map(|gpu| gpu.set())
    }

    /// Targets move from `from` to `to`, which install.
    fn retarget(&mut self, from: &[u32], to: &[u32]) -> ShDrainOutcome {
        let change = ShDrainBatch {
            target_remove: from.to_vec(),
            target_add: to.to_vec(),
            evictions: from.to_vec(),
            mandatory: to.to_vec(),
            ..ShDrainBatch::default()
        };
        self.f
            .drain_batch(&self.device, &self.queue, change, to)
            .expect("install drain")
    }

    fn drain(&mut self) -> ShDrainOutcome {
        self.f
            .drain_batch(&self.device, &self.queue, ShDrainBatch::default(), &[])
            .expect("SH drain")
    }

    /// One frame over `rows`: whether every pass composed, and the rows each
    /// planned.
    fn frame(&mut self, rows: FrameRows) -> (bool, [Vec<u32>; 3]) {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let composed = self
            .f
            .record_lit_compose(&self.device, &self.queue, &mut encoder, &self.light, rows)
            .iter()
            .all(Result::is_ok);
        self.queue.submit([encoder.finish()]);
        let plan = self.f.state.compose_frame_plan.as_ref().unwrap();
        (composed, plan.ordered().map(|pass| pass.rows().to_vec()))
    }

    fn held_frame(&mut self, row_passes: usize) -> [Vec<u32>; 3] {
        let (composed, rows) = self.frame(FrameRows::Held { row_passes });
        assert!(composed);
        rows
    }

    /// A frame that draws the level with every row in view.
    fn drawn_frame(&mut self) -> [Vec<u32>; 3] {
        let (composed, rows) = self.frame(FrameRows::Drawn {
            gated: true,
            whole: false,
        });
        assert!(composed);
        rows
    }

    /// Hold both clusters until they settle, composing at most `row_passes`
    /// a frame, then publish the level.
    fn settle_and_publish(&mut self, row_passes: usize) {
        self.retarget(&[], &[0, 1]);
        for _ in 0..4 {
            self.held_frame(row_passes);
            self.drain();
        }
        assert_eq!(self.f.state.sampleable, BTreeSet::from([0, 1]));
        self.f.state.enter_play();
    }

    /// The composed atlases: indirect, promotion-free direct, handoff direct.
    fn composed(&self) -> [Vec<u8>; 3] {
        let gpu = self.f.state.gpu.as_ref().unwrap();
        [
            &gpu.total,
            &gpu.direct_atlas.as_ref().unwrap().texture,
            &gpu.direct_handoff.as_ref().unwrap().texture,
        ]
        .map(|texture| read_pool(&self.device, &self.queue, texture))
    }

    /// The composed atlases are what composing every resident row now, from
    /// the same light, writes.
    fn assert_equals_a_full_compose(&mut self) {
        let composed = self.composed();
        let (ok, rows) = self.frame(FrameRows::Drawn {
            gated: true,
            whole: true,
        });
        assert!(ok);
        assert_eq!(rows, [[0, 1]; 3], "every row, every pass");
        assert!(composed == self.composed(), "a composed atlas differs");
    }

    /// The clusters whose every probe the sampler reads a valid word for;
    /// every other cluster's probes read none.
    fn sampled(&self) -> Vec<u32> {
        let words = gpu_sampled_words(&self.f, &self.device, &self.queue);
        (0..2)
            .filter(|&cluster| {
                let probes = self.f.map.cluster_probes(cluster);
                let valid = probes
                    .iter()
                    .filter(|&&dense| words[dense as usize] != 0)
                    .count();
                assert!(
                    valid == 0 || valid == probes.len(),
                    "cluster {cluster} is sampled in part"
                );
                valid > 0
            })
            .collect()
    }

    /// The slots `cluster`'s compose words name.
    fn slots(&self, cluster: u32) -> BTreeSet<u32> {
        self.f
            .map
            .cluster_probes(cluster)
            .iter()
            .map(|&dense| {
                decode_probe_indirection_word(self.f.state.compose_words[dense as usize]).slot
            })
            .collect()
    }

    fn first_time_row_passes(&self) -> u64 {
        self.f.state.snapshot().first_time_row_passes
    }
}

/// Two clusters of one affinity row each.
fn two_rows() -> SyntheticMap {
    SyntheticMap::new([8, 4, 4], [1, 1, 1])
}

/// An animated baked light, `lit` by its curve or off.
fn lamp(lit: bool) -> AnimationDescriptor {
    AnimationDescriptor {
        period: 1.0,
        base_color: [1.0; 3],
        brightness: vec![0.25, 1.0, 0.5, 0.75],
        start_active: u32::from(lit),
        ..AnimationDescriptor::default()
    }
}

/// Fewer terms than [`LightTermMask::ALL`], darkening every composed atlas.
fn dimmed() -> LightTermMask {
    let mut mask = LightTermMask::ALL;
    mask.set_enabled(LightTermMask::INDIRECT_STATIC, false);
    mask.set_enabled(LightTermMask::BAKED_DIRECT_STATIC, false);
    mask
}

#[test]
fn a_held_cluster_turns_sampleable_a_drain_after_its_own_compose() {
    let test = "a_held_cluster_turns_sampleable_a_drain_after_its_own_compose";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    set.retarget(&[], &[0, 1]);
    assert_eq!(set.drain().sampleable, [0u32; 0], "landed, not composed");
    for (row, before, after) in [(0, &[][..], &[0][..]), (1, &[0], &[0, 1])] {
        assert_eq!(set.held_frame(ONE_ROW), [[row]; 3]);
        assert_eq!(set.sampled(), before, "the frame that composes it");
        assert_eq!(set.drain().sampleable, [row]);
        assert_eq!(set.sampled(), after);
    }
}

/// Both orders' caps, and one so small each row takes a frame of its own.
#[test]
fn a_settled_levels_first_drawn_frame_composes_nothing_in_any_pass() {
    let test = "a_settled_levels_first_drawn_frame_composes_nothing_in_any_pass";
    let Some(gpu) = Gpu::new(test) else {
        return;
    };
    for cap in [ONE_ROW, HELD_ROW_PASSES_BESIDE, HELD_ROW_PASSES_LOADING] {
        let mut set = gpu.set_with_moving_light(false);
        set.settle_and_publish(cap);
        assert_eq!(set.drawn_frame(), [[0u32; 0]; 3], "cap {cap}");
        assert_eq!(set.first_time_row_passes(), 0);
        assert_eq!(set.sampled(), [0, 1]);
        set.assert_equals_a_full_compose();
    }
}

/// P109. The lamp reaches both rows in the indirect and animated passes; the
/// mover closes a baked light of row 0, whose static pass feeds the animated.
#[test]
fn a_first_drawn_frame_recomposes_what_a_lamp_and_a_mover_changed() {
    let test = "a_first_drawn_frame_recomposes_what_a_lamp_and_a_mover_changed";
    let Some(gpu) = Gpu::new(test) else {
        return;
    };
    let none = Vec::<u32>::new;
    for (lit, travel, expected) in [
        (true, 1.0, [vec![0, 1], none(), vec![0, 1]]),
        (false, 0.5, [none(), vec![0], vec![0]]),
        (true, 0.5, [vec![0, 1], vec![0], vec![0, 1]]),
    ] {
        let mut set = gpu.set_with_moving_light(lit);
        set.light.time = 0.3;
        set.settle_and_publish(ONE_ROW);
        let held = set.composed();
        set.light.time = 0.7;
        set.light.movers = vec![mover_at(travel)];
        assert_eq!(set.drawn_frame(), expected, "lit {lit}, travel {travel}");
        assert_eq!(set.first_time_row_passes(), 0);
        assert!(set.composed() != held, "the change reaches an atlas");
        set.assert_equals_a_full_compose();
    }
}

/// P21: a `levelLoad` command turns the lamp on after the publish.
#[test]
fn a_lamp_lit_at_the_commit_shows_in_the_first_drawn_frames_rows() {
    let test = "a_lamp_lit_at_the_commit_shows_in_the_first_drawn_frames_rows";
    let Some(gpu) = Gpu::new(test) else {
        return;
    };
    let mut set = gpu.set_with_moving_light(false);
    set.light.time = 0.7;
    set.settle_and_publish(HELD_ROW_PASSES_BESIDE);
    let dark = set.composed();
    set.f.sh.animation.set_active(0, true);
    set.f.sh.animation.upload_descriptors_if_dirty(&set.queue);
    assert_eq!(set.drawn_frame(), [vec![0, 1], vec![], vec![0, 1]]);
    assert_eq!(set.first_time_row_passes(), 0);
    let [indirect, direct, _] = set.composed();
    assert!(indirect != dark[0] && direct != dark[1], "the lamp is lit");
    set.assert_equals_a_full_compose();
}

#[test]
fn a_first_drawn_frame_recomposes_every_row_the_light_terms_changed() {
    let test = "a_first_drawn_frame_recomposes_every_row_the_light_terms_changed";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    set.settle_and_publish(ONE_ROW);
    let lit = set.composed();
    set.light.mask = dimmed();
    assert_eq!(set.drawn_frame(), [[0, 1]; 3]);
    assert_eq!(set.first_time_row_passes(), 0);
    for (lit, dimmed) in lit.iter().zip(&set.composed()) {
        assert!(lit != dimmed, "every atlas follows the light terms");
    }
    set.assert_equals_a_full_compose();
}

/// A static light's fade, one light at a time: each frame rewrites its rows
/// of the handoff atlas and no others, and leaves every atlas as a compose of
/// every row would. One moved out of view is owed to the frame that sees it.
#[test]
fn a_fading_light_recomposes_its_own_rows_to_a_full_composes_bytes() {
    let test = "a_fading_light_recomposes_its_own_rows_to_a_full_composes_bytes";
    let Some(gpu) = Gpu::new(test) else {
        return;
    };
    let mut set = gpu.set_with_promotable_lights(false);
    set.settle_and_publish(HELD_ROW_PASSES_LOADING);
    let mut before = set.composed();
    let mut fade = |set: &mut Set, light: usize, weight: f32, rows: Vec<u32>| {
        set.light.static_weights[light] = weight;
        assert_eq!(set.drawn_frame(), [vec![], rows.clone(), rows]);
        let after = set.composed();
        assert!(before[..2] == after[..2], "bounce and the free atlas hold");
        assert!(before[2] != after[2], "light {light} at {weight}");
        before = after;
        set.assert_equals_a_full_compose();
    };
    for (light, rows) in [(0, vec![0]), (1, vec![1]), (2, vec![0, 1])] {
        for weight in [0.25, 0.5, 0.75] {
            fade(&mut set, light, weight, rows.clone());
        }
    }

    set.light.static_weights[1] = 0.0;
    let (composed, rows) = set.frame(FrameRows::Drawn {
        gated: false,
        whole: false,
    });
    assert!(composed);
    assert_eq!(rows, [[0u32; 0]; 3], "no row is in view");
    fade(&mut set, 0, 1.0, vec![0, 1]);
    assert_eq!(set.drawn_frame(), [[0u32; 0]; 3], "the fades are over");
}

/// An animated light's promotion. Dark, its weight alone names its row; lit,
/// the curve composes every lamp's row each frame, the weight's among them.
#[test]
fn a_promoted_lamp_recomposes_its_row_to_a_full_composes_bytes() {
    let test = "a_promoted_lamp_recomposes_its_row_to_a_full_composes_bytes";
    let Some(gpu) = Gpu::new(test) else {
        return;
    };
    for (lit, rows) in [(false, vec![1]), (true, vec![0, 1])] {
        let mut set = gpu.set_with_promotable_lights(lit);
        set.light.time = 0.3;
        set.settle_and_publish(HELD_ROW_PASSES_LOADING);
        set.drawn_frame();
        let before = set.composed();
        set.light.animated_promotions[1] = PromotedBakedLightState {
            weight: 0.5,
            pool_kind: Some(PromotedShadowPoolKind::Spot),
            ..PromotedBakedLightState::default()
        };
        assert_eq!(
            set.drawn_frame(),
            [if lit { vec![0, 1] } else { vec![] }, vec![], rows]
        );
        assert_eq!(set.composed()[2] != before[2], lit, "lit {lit}");
        set.assert_equals_a_full_compose();
    }
}

/// A light a held level promotes ahead composes its own rows in the frames that
/// hold the level, rows never composed first. The frame that first draws it
/// recomposes the rows of a light whose weight that frame changed, and no other.
#[test]
fn a_held_levels_promoted_lights_compose_ahead_and_a_refused_one_alone_again() {
    let test = "a_held_levels_promoted_lights_compose_ahead_and_a_refused_one_alone_again";
    let Some(gpu) = Gpu::new(test) else {
        return;
    };
    let predicted = PromotedBakedLightState {
        weight: 1.0,
        ..PromotedBakedLightState::default()
    };
    let none = Vec::<u32>::new;
    let hold = |set: &mut Set, passes: [Vec<u32>; 3]| {
        assert_eq!(set.held_frame(HELD_ROW_PASSES_BESIDE), passes);
        set.drain();
    };
    for (refuse, rows) in [
        ("neither", [none(), none(), none()]),
        ("the static light", [none(), vec![0], vec![0]]),
        ("the lamp", [none(), none(), vec![1]]),
    ] {
        let mut set = gpu.set_with_promotable_lights(false);
        set.retarget(&[], &[0, 1]);
        hold(&mut set, [[0, 1]; 3].map(Vec::from));
        hold(&mut set, [none(), none(), none()]);
        let plain = set.composed();

        set.light.static_weights[0] = 1.0;
        set.light.animated_promotions[1] = predicted;
        hold(&mut set, [none(), vec![0], vec![0, 1]]);
        hold(&mut set, [none(), none(), none()]);
        let held = set.composed();
        assert!(plain[..2] == held[..2], "bounce and the free atlas hold");
        assert!(plain[2] != held[2], "the light left the handoff atlas");

        // Published, the frame seats both lights but the one it refuses.
        set.f.state.enter_play();
        set.light.animated_promotions[1].pool_kind = Some(PromotedShadowPoolKind::Spot);
        match refuse {
            "the static light" => set.light.static_weights[0] = 0.0,
            "the lamp" => set.light.animated_promotions[1] = Default::default(),
            _ => {}
        }
        assert_eq!(set.drawn_frame(), rows, "refused: {refuse}");
        assert_eq!(set.first_time_row_passes(), 0);
        set.assert_equals_a_full_compose();
    }
}

/// P69: whichever pass fails, no frame samples the clusters it left
/// uncomposed, the settle is told, and the next frame tries them again.
#[test]
fn a_failed_held_compose_leaves_its_clusters_unsampled_and_is_tried_again() {
    let test = "a_failed_held_compose_leaves_its_clusters_unsampled_and_is_tried_again";
    let Some(gpu) = Gpu::new(test) else {
        return;
    };
    for pass in PASSES {
        let mut set = gpu.set();
        set.retarget(&[], &[0, 1]);
        set.f.state.fail_compose_passes(&[pass]);
        for _ in 0..2 {
            let held = FrameRows::Held {
                row_passes: HELD_ROW_PASSES_BESIDE,
            };
            assert!(!set.frame(held).0, "{pass:?}");
            let outcome = set.drain();
            assert_eq!(outcome.sampleable, [0u32; 0], "{pass:?}");
            assert!(outcome.compose_behind, "{pass:?}: the settle waits");
            assert_eq!(set.sampled(), [0u32; 0], "{pass:?}");
        }
        set.f.state.fail_compose_passes(&[]);
        set.held_frame(HELD_ROW_PASSES_BESIDE);
        let outcome = set.drain();
        assert_eq!(outcome.sampleable, [0, 1], "{pass:?}");
        assert!(!outcome.compose_behind, "{pass:?}");
        assert_eq!(set.sampled(), [0, 1], "{pass:?}: recovered");
        set.f.state.enter_play();
        set.drawn_frame();
        set.assert_equals_a_full_compose();
    }
}

/// Once a compose covered the set, one that fails takes no word back.
#[test]
fn a_failed_compose_in_play_takes_no_word_back() {
    let test = "a_failed_compose_in_play_takes_no_word_back";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    set.settle_and_publish(ONE_ROW);
    set.f.state.fail_compose_passes(&[ComposePass::Indirect]);
    set.light.mask = dimmed();
    let drawn = FrameRows::Drawn {
        gated: true,
        whole: false,
    };
    assert!(!set.frame(drawn).0);
    set.drain();
    assert_eq!(set.sampled(), [0, 1]);
}

/// P80: a cluster that left a held settle set goes under an invalid word
/// before another takes its slots, whether or not it had composed.
#[test]
fn an_evicted_held_clusters_words_are_zero_before_its_slots_are_reused() {
    let test = "an_evicted_held_clusters_words_are_zero_before_its_slots_are_reused";
    let Some(gpu) = Gpu::new(test) else {
        return;
    };
    for composed in [true, false] {
        let mut set = gpu.set();
        set.retarget(&[], &[0]);
        if composed {
            set.held_frame(HELD_ROW_PASSES_BESIDE);
        }
        set.drain();
        assert_eq!(set.sampled().len(), usize::from(composed));
        let slots = set.slots(0);

        set.retarget(&[0], &[1]);
        assert_eq!(set.slots(1), slots, "cluster 1 took cluster 0's slots");
        assert_eq!(set.sampled(), [0u32; 0], "composed {composed}");
        // Published with cluster 1 uncomposed, no frame samples it early.
        set.f.state.enter_play();
        for composes in [&[][..], &[1]] {
            assert_eq!(set.drawn_frame()[0], composes);
            assert_eq!(set.sampled(), [0u32; 0]);
        }
        set.drain();
        assert_eq!(set.sampled(), [1], "a drain after its compose");
    }
}

/// A new session over a held level clears the old one's words over drains.
/// No frame samples a row of either that never composed.
#[test]
fn a_held_levels_session_clear_leaves_no_uncomposed_row_sampled() {
    let test = "a_held_levels_session_clear_leaves_no_uncomposed_row_sampled";
    let Some(gpu) = Gpu::new(test) else {
        return;
    };
    for composed in [&[][..], &[0]] {
        let mut set = gpu.set();
        set.retarget(&[], &[0, 1]);
        if !composed.is_empty() {
            set.held_frame(ONE_ROW);
        }
        set.drain();
        assert_eq!(set.sampled(), composed);
        set.f.state.set_landing_policy(LandingPolicy::FixedCount(1));
        let mut replace = ShDrainBatch {
            generation: set.f.state.generation + 1,
            content_tag: set.f.state.content_tag,
            target_reset: Some(vec![0b11]),
            ..ShDrainBatch::default()
        };
        for drains in 0.. {
            assert!(drains < 64, "the clear never landed");
            let Set {
                f, device, queue, ..
            } = &mut set;
            let outcome = f
                .state
                .drain(device, queue, &mut f.sh, &f.weights, replace)
                .expect("SH drain");
            assert_eq!(set.held_frame(HELD_ROW_PASSES_BESIDE), [[0u32; 0]; 3]);
            assert!(
                set.sampled()
                    .iter()
                    .all(|cluster| composed.contains(cluster))
            );
            if !outcome.clearing {
                break;
            }
            replace = ShDrainBatch {
                generation: set.f.state.generation,
                content_tag: set.f.state.content_tag,
                ..ShDrainBatch::default()
            };
        }
        assert_eq!(set.sampled(), [0u32; 0], "the old session is gone");
    }
}

#[test]
fn a_landed_cluster_is_on_its_way_only_while_something_will_promote_it() {
    let test = "a_landed_cluster_is_on_its_way_only_while_something_will_promote_it";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    let on_its_way = |set: &Set| set.f.state.a_cluster_will_turn_sampleable(|_| true);
    assert!(!on_its_way(&set), "nothing is installed");
    set.retarget(&[], &[0]);
    set.drain();
    assert!(on_its_way(&set), "a held frame will compose it");
    assert!(set.f.state.a_victim_is_on_its_way(&[1]));
    let mandatory = [0];
    assert!(
        !set.f.state.a_victim_is_on_its_way(&mandatory),
        "no shrink waits for what it may not evict"
    );
    set.f.state.hold_compose();
    assert!(!on_its_way(&set), "no frame composes the set");
    set.f.state.frame_held();

    set.f.state.fail_compose_passes(&[ComposePass::Indirect]);
    let held = FrameRows::Held {
        row_passes: ONE_ROW,
    };
    set.frame(held);
    assert!(!on_its_way(&set), "the frame's compose was refused");
    set.f.state.fail_compose_passes(&[]);
    set.frame(held);
    assert!(on_its_way(&set), "a later one was not");
    set.f.state.hold_compose();
    assert!(
        on_its_way(&set),
        "composed, it only waits for its promotion"
    );
    assert_eq!(set.drain().sampleable, [0]);
    assert!(!on_its_way(&set), "its controller has heard");
}

/// Its promotion is out, and no later compose or hold takes it back.
#[test]
fn a_promotion_on_its_way_lands_though_no_later_frame_composes_the_level() {
    let test = "a_promotion_on_its_way_lands_though_no_later_frame_composes_the_level";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    set.retarget(&[], &[0]);
    set.drain();
    set.held_frame(ONE_ROW);
    set.f.state.set_landing_policy(LandingPolicy::FixedCount(2));
    assert_eq!(set.drain().sampleable, [0u32; 0]);
    set.f.state.hold_compose();
    assert_eq!(set.drain().sampleable, [0u32; 0]);
    assert!(set.f.state.a_cluster_will_turn_sampleable(|_| true));
    assert_eq!(set.drain().sampleable, [0]);
    assert!(!set.f.state.a_cluster_will_turn_sampleable(|_| true));
}
