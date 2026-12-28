//! The renderer's growth lane without its GPU: when each pool's next generation is whole.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_render_cpu::lightmap_pool::{PerPool, PoolKind};
use postretro_render_cpu::streaming_gpu_limits::streaming_gpu_limits;

/// Frames each later zeroing job takes: the frame thread queues one a poll,
/// and the next frame's drain finds it done.
const ZEROING_FRAMES: u64 = 1;

/// A generation asked for: the layers no job has zeroed, and the frame that
/// finds the job out done.
#[derive(Debug, Clone, Copy)]
struct Building {
    layers_left: u32,
    done_on: u64,
}

/// One job a pool at a time, the first of which creates the generation too.
#[derive(Debug)]
pub(super) struct GenerationLane {
    building: PerPool<Option<Building>>,
    creation_frames: u64,
}

impl GenerationLane {
    pub(super) fn new(creation_frames: u64) -> Self {
        Self {
            building: PerPool::default(),
            creation_frames,
        }
    }

    /// Ask for `kind`'s next generation, `layers` of it to zero.
    pub(super) fn request(&mut self, kind: PoolKind, layers: u32, frame: u64) {
        let asked = Building {
            layers_left: layers,
            done_on: frame + self.creation_frames,
        };
        assert!(
            self.building[kind].replace(asked).is_none(),
            "one generation a pool"
        );
    }

    /// Before a drain plans: whether `kind`'s generation became whole. The
    /// synchronous preload waits for every job (`settle`).
    pub(super) fn poll(&mut self, kind: PoolKind, frame: u64, settle: bool) -> bool {
        let Some(building) = &mut self.building[kind] else {
            return false;
        };
        if !settle {
            if frame < building.done_on {
                return false;
            }
            let zeroed = streaming_gpu_limits().growth_layers_per_drain;
            building.layers_left = building.layers_left.saturating_sub(zeroed);
            if building.layers_left > 0 {
                building.done_on = frame + ZEROING_FRAMES;
                return false;
            }
        }
        self.building[kind] = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIND: PoolKind = PoolKind::Lightmap;

    /// The frame whose first drain finds the generation whole, two drains a
    /// frame.
    fn whole_on(layers: u32) -> u64 {
        let mut lane = GenerationLane::new(3);
        lane.request(KIND, layers, 10);
        (0..40)
            .map(|drain| 10 + drain / 2)
            .find(|&frame| lane.poll(KIND, frame, false))
            .expect("a generation arrives")
    }

    // The upload thread zeroes a drain's bound of layers a job, one job out.
    #[test]
    fn a_generation_arrives_after_its_creation_and_a_frame_for_each_further_job() {
        assert_eq!(streaming_gpu_limits().growth_layers_per_drain, 2);
        assert_eq!(whole_on(1), 13);
        assert_eq!(whole_on(2), 13);
        assert_eq!(whole_on(3), 14);
        assert_eq!(whole_on(5), 15);
    }

    #[test]
    fn a_preload_waits_for_every_job_and_each_arrival_is_heard_once() {
        let mut lane = GenerationLane::new(3);
        assert!(!lane.poll(KIND, 0, true), "nothing asked for");
        lane.request(KIND, 9, 0);
        assert!(!lane.poll(PoolKind::Mask, 0, true));
        assert!(lane.poll(KIND, 0, true));
        assert!(!lane.poll(KIND, 0, true));
    }
}
