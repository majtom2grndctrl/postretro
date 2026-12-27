//! GPU proofs of clusters promoted before their first compose: an
//! unpublished set's settle clusters turn sampleable as their words land, the
//! first frame that draws them composes their rows whatever its gates, and no
//! probe is sampled over a row no compose covered.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use std::collections::BTreeSet;

use super::pool_readback_test_support::read_pool;
use super::shared_storage_tests::gpu_sampled_words;
use super::stream_tests::{Rig, WIDE, eight_clusters};
use super::*;
use crate::render::gpu_test_harness::{GpuCtx, bc_gpu_or_skip};
use crate::render::sh_indirection::decode_probe_indirection_word;
use crate::render::sh_streaming::compose_plan::ComposePass;
use crate::render::uploads::stream_landing::LandingPolicy;
use postretro_level_loader::ShDrainOutcome;

/// f16 0.25 of base radiance and 0.125 a light's delta.
const FILL: PayloadFill = PayloadFill {
    atlas: 0x3400,
    sparse_tile: 0x3000,
};

/// A two-cluster set that composes every pass, no frame having drawn it:
/// cluster `n` holds affinity row `n` alone.
struct Set {
    f: UploadOrderSh,
    device: GpuDevice,
    queue: UploadQueue,
}

impl Set {
    fn new(test: &str) -> Option<Self> {
        let GpuCtx { device, queue: raw } = bc_gpu_or_skip(test)?;
        let mut f = UploadOrderSh::with_direct_compose(&device, &raw);
        f.payload_fill = FILL;
        f.state.targets.clear();
        let queue = UploadQueue::new(&device, raw, true);
        Some(Self { f, device, queue })
    }

    /// Targets move from `from` to `to`, which install; `settle` names what
    /// may promote before a compose. A second drain lets the installs promote.
    fn retarget(&mut self, from: &[u32], to: &[u32], settle: &[u32]) -> ShDrainOutcome {
        let change = ShDrainBatch {
            target_remove: from.to_vec(),
            target_add: to.to_vec(),
            evictions: from.to_vec(),
            mandatory: to.to_vec(),
            settle: settle.to_vec(),
            ..ShDrainBatch::default()
        };
        self.f
            .drain_batch(&self.device, &self.queue, change, to)
            .expect("install drain");
        self.drain(settle)
    }

    fn drain(&mut self, settle: &[u32]) -> ShDrainOutcome {
        let batch = ShDrainBatch {
            settle: settle.to_vec(),
            ..ShDrainBatch::default()
        };
        self.f
            .drain_batch(&self.device, &self.queue, batch, &[])
            .expect("SH drain")
    }

    /// One drawn frame under `mask` whose gates pass no row: the clusters it
    /// withdrew.
    fn frame(&mut self, mask: LightTermMask) -> Vec<u32> {
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let composed = self
            .f
            .record_compose(&self.device, &self.queue, &mut encoder, mask, false, false)
            .iter()
            .all(Result::is_ok);
        let references = self.f.sh.depth_tiles.references();
        let withdrawn = self
            .f
            .state
            .finish_first_compose(&self.queue, references, composed)
            .expect("the frame's words");
        self.queue.submit([encoder.finish()]);
        withdrawn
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

    fn indirect_rows_composed(&self) -> u64 {
        self.f.state.snapshot().indirect_compose.rows_composed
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
fn a_settle_cluster_is_sampleable_with_no_compose_and_another_is_not() {
    let test = "a_settle_cluster_is_sampleable_with_no_compose_and_another_is_not";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    let outcome = set.retarget(&[], &[0, 1], &[0]);
    assert_eq!(outcome.sampleable, [0], "what a settle waits for");
    assert_eq!(set.sampled(), [0]);
    assert_eq!(set.f.state.owed_rows(), [0]);
    assert_eq!(set.f.state.indirect_compose_epoch, 0, "nothing composed");
}

/// P21.
#[test]
fn the_first_frame_composes_settle_rows_under_that_frames_light_terms() {
    let test = "the_first_frame_composes_settle_rows_under_that_frames_light_terms";
    let Some(mut warm) = Set::new(test) else {
        return;
    };
    warm.retarget(&[], &[0, 1], &[]);
    warm.frame(LightTermMask::ALL);
    let lit = warm.composed();
    warm.drain(&[]);
    warm.frame(dimmed());
    let warm = warm.composed();
    for (lit, dimmed) in lit.iter().zip(&warm) {
        assert_ne!(lit, dimmed, "every atlas follows the light terms");
    }

    let mut first = Set::new(test).expect("the adapter is here");
    first.retarget(&[], &[0, 1], &[0, 1]);
    assert_eq!(first.sampled(), [0, 1], "sampled before any compose");
    assert_eq!(first.frame(dimmed()), [0u32; 0]);
    assert!(
        first.composed() == warm,
        "the first frame draws a warm one's"
    );
    assert_eq!(first.sampled(), [0, 1]);
    assert!(first.f.state.owed_rows().is_empty());
}

/// P80, the cluster still resident.
#[test]
fn a_superseded_settle_clusters_rows_compose_with_the_new_ones() {
    let test = "a_superseded_settle_clusters_rows_compose_with_the_new_ones";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    set.retarget(&[], &[0], &[0]);
    set.retarget(&[], &[1], &[1]);
    assert_eq!(set.sampled(), [0, 1]);
    assert_eq!(set.f.state.owed_rows(), [0, 1]);
    set.frame(LightTermMask::ALL);
    assert_eq!(set.indirect_rows_composed(), 2);
    assert!(set.f.state.owed_rows().is_empty());
}

/// P69: whichever pass fails, that frame samples no probe of the set, nor
/// does a later one until a compose covers them; then they promote as in play.
#[test]
fn a_failed_first_compose_samples_nothing_until_one_covers_it() {
    let test = "a_failed_first_compose_samples_nothing_until_one_covers_it";
    for pass in [
        ComposePass::Indirect,
        ComposePass::StaticDirect,
        ComposePass::AnimatedDirect,
    ] {
        let Some(mut set) = Set::new(test) else {
            return;
        };
        set.retarget(&[], &[0, 1], &[0, 1]);
        set.f.state.fail_compose_passes(&[pass]);
        assert_eq!(set.frame(LightTermMask::ALL), [0, 1], "{pass:?}");
        assert!(set.sampled().is_empty(), "{pass:?}: that same frame");
        // Published now, so no drain names a settle set.
        assert!(set.drain(&[]).sampleable.is_empty(), "{pass:?}");
        assert_eq!(set.frame(LightTermMask::ALL), [0u32; 0], "{pass:?}");
        assert!(set.sampled().is_empty(), "{pass:?}: the next frame");

        set.f.state.fail_compose_passes(&[]);
        set.frame(LightTermMask::ALL);
        assert!(set.sampled().is_empty(), "{pass:?}: a drain after compose");
        assert_eq!(set.drain(&[]).sampleable, [0, 1], "{pass:?}");
        assert_eq!(set.sampled(), [0, 1], "{pass:?}: recovered");
    }
}

/// Once a compose covered the set, one that fails takes no word back.
#[test]
fn a_failed_compose_in_play_takes_no_word_back() {
    let test = "a_failed_compose_in_play_takes_no_word_back";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    set.retarget(&[], &[0, 1], &[0, 1]);
    set.frame(LightTermMask::ALL);
    set.f.state.fail_compose_passes(&[ComposePass::Indirect]);
    assert_eq!(set.frame(dimmed()), [0u32; 0]);
    assert_eq!(set.sampled(), [0, 1]);
}

/// P80, the cluster evicted: its slots go to another before the first frame,
/// whose own promotion came before the publish (`settle` names it) or waits
/// for a compose after it (`settle` is empty).
#[test]
fn slots_of_an_early_promoted_cluster_are_reused_under_an_invalid_word() {
    let test = "slots_of_an_early_promoted_cluster_are_reused_under_an_invalid_word";
    for settle in [&[1][..], &[]] {
        let Some(mut set) = Set::new(test) else {
            return;
        };
        set.retarget(&[], &[0], &[0]);
        assert_eq!(set.sampled(), [0]);
        let slots = set.slots(0);

        set.retarget(&[0], &[1], settle);
        assert_eq!(set.slots(1), slots, "cluster 1 took cluster 0's slots");
        assert_eq!(set.sampled(), settle, "{settle:?}: cluster 0's words went");
        assert_eq!(set.frame(LightTermMask::ALL), [0u32; 0]);
        assert_eq!(set.indirect_rows_composed(), 1, "{settle:?}: row 1 alone");
        assert_eq!(set.sampled(), settle, "{settle:?}: the first frame");
        set.drain(&[]);
        assert_eq!(set.sampled(), [1], "{settle:?}: a drain later");
    }
}

/// A controller replaced before the first frame clears the pool over drains:
/// a frame drawn meanwhile samples no row that never composed.
#[test]
fn a_replacement_clear_hides_uncomposed_rows_while_it_lands() {
    let test = "a_replacement_clear_hides_uncomposed_rows_while_it_lands";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    set.retarget(&[], &[0, 1], &[0, 1]);
    set.f.state.set_landing_policy(LandingPolicy::FixedCount(1));
    let replace = ShDrainBatch {
        generation: set.f.state.generation + 1,
        content_tag: set.f.state.content_tag,
        target_reset: Some(vec![0b11]),
        ..ShDrainBatch::default()
    };
    let Set { f, device, queue } = &mut set;
    let outcome = f
        .state
        .drain(device, queue, &mut f.sh, &f.weights, replace)
        .expect("SH drain");
    assert!(outcome.clearing);
    assert_eq!(set.sampled(), [0, 1], "the zeros are out");
    set.frame(LightTermMask::ALL);
    assert!(set.sampled().is_empty());
}

/// P80 with the eviction's zeros still out at the first frame: the frame
/// samples none of the evicted cluster's words, which no compose covers.
#[test]
fn an_evicted_uncomposed_cluster_is_hidden_before_its_zeros_land() {
    let test = "an_evicted_uncomposed_cluster_is_hidden_before_its_zeros_land";
    let Some(GpuCtx { device, queue: raw }) = bc_gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(&device, raw, eight_clusters(), LandingPolicy::Bounded, WIDE);
    let settle = || ShDrainBatch {
        mandatory: vec![0, 1],
        settle: vec![0, 1],
        ..ShDrainBatch::default()
    };
    rig.drain_batch(settle(), &[0, 1]).unwrap();
    rig.land_everything();
    rig.drain_batch(settle(), &[]).unwrap();
    rig.land_everything();
    assert_eq!(rig.f.state.sampleable, BTreeSet::from([0, 1]));

    let release = rig.park();
    rig.evict(&[0]);
    let evicted = rig.f.map.cluster_probes(0);
    let valid = |rig: &Rig| {
        let words = rig.sampled_words();
        evicted
            .iter()
            .filter(|&&at| words[at as usize] != 0)
            .count()
    };
    assert_eq!(valid(&rig), evicted.len(), "the zeros are out");
    let mut encoder = device.create_command_encoder(&Default::default());
    let mask = LightTermMask::ALL;
    let results = rig
        .f
        .record_compose(&device, &rig.queue, &mut encoder, mask, false, false);
    assert!(results.iter().all(Result::is_ok));
    let references = rig.f.sh.depth_tiles.references();
    rig.f
        .state
        .finish_first_compose(&rig.queue, references, true)
        .unwrap();
    rig.queue.submit([encoder.finish()]);
    assert_eq!(valid(&rig), 0, "the first frame samples none of them");
    let words = rig.sampled_words();
    let kept = rig.f.map.cluster_probes(1);
    assert!(kept.iter().all(|&at| words[at as usize] != 0));
    drop(release);
    rig.wait_idle();
    rig.land_everything();
    assert_eq!(rig.sampled_words(), rig.f.state.sampled_words);
}

#[test]
fn a_landed_cluster_is_on_its_way_only_while_something_will_promote_it() {
    let test = "a_landed_cluster_is_on_its_way_only_while_something_will_promote_it";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    let on_its_way = |set: &Set| set.f.state.a_cluster_will_turn_sampleable(|_| true);
    assert!(!on_its_way(&set), "nothing is installed");
    set.retarget(&[], &[0], &[]);
    assert!(on_its_way(&set), "a frame will compose it");
    assert!(set.f.state.a_victim_is_on_its_way(&[1]));
    let mandatory = [0];
    assert!(
        !set.f.state.a_victim_is_on_its_way(&mandatory),
        "no shrink waits for what it may not evict"
    );
    set.f.state.set_drawn(false);
    assert!(!on_its_way(&set), "no frame draws the set");
    set.f.state.settle_before_compose(vec![0]);
    assert!(on_its_way(&set), "it needs no compose");
    set.f.state.settle_before_compose(Vec::new());

    set.f.state.set_drawn(true);
    set.f.state.fail_compose_passes(&[ComposePass::Indirect]);
    set.frame(LightTermMask::ALL);
    assert!(!on_its_way(&set), "the frame's compose was refused");
    set.f.state.fail_compose_passes(&[]);
    set.frame(LightTermMask::ALL);
    assert!(on_its_way(&set), "a later one was not");
    set.f.state.set_drawn(false);
    assert!(
        on_its_way(&set),
        "composed, it only waits for its promotion"
    );
    assert_eq!(set.drain(&[]).sampleable, [0]);
    assert!(!on_its_way(&set), "its controller has heard");
}

/// Its promotion is out, and no later settle set or compose takes it back.
#[test]
fn a_settle_cluster_out_of_the_set_is_still_on_its_way_once_promoted() {
    let test = "a_settle_cluster_out_of_the_set_is_still_on_its_way_once_promoted";
    let Some(mut set) = Set::new(test) else {
        return;
    };
    set.f.state.set_drawn(false);
    set.retarget(&[], &[0], &[]);
    let policy = LandingPolicy::FixedCount(2);
    set.f.state.set_landing_policy(policy);
    assert_eq!(set.drain(&[0]).sampleable, [0u32; 0]);
    assert_eq!(set.drain(&[]).sampleable, [0u32; 0]);
    assert!(set.f.state.a_cluster_will_turn_sampleable(|_| true));
    assert_eq!(set.drain(&[]).sampleable, [0]);
    assert!(!set.f.state.a_cluster_will_turn_sampleable(|_| true));
}
