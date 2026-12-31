//! The frame cost rig's other way to commit: the swap itself, then the stepper's
//! frames, as play will run them. `POSTRETRO_FRAME_COST_COMMIT=swap` takes it
//! wherever the run names a seam (`POSTRETRO_FRAME_COST_SEAM`). The swap frame
//! is filed as the commit and each frame after it as `stepper`.
//! See: context/lib/boot_sequence.md §3 (Swap in parts, The stepper)

use super::*;

/// `POSTRETRO_FRAME_COST_COMMIT`: whether the run swaps instead of committing
/// the whole level on one frame.
pub(super) fn commits_by_swap() -> bool {
    match std::env::var("POSTRETRO_FRAME_COST_COMMIT").as_deref() {
        Err(_) | Ok("whole") => false,
        Ok("swap") => true,
        Ok(named) => {
            panic!("POSTRETRO_FRAME_COST_COMMIT: {named:?} is neither `whole` nor `swap`")
        }
    }
}

impl Rig {
    /// Swap to the held level through `seam` and run every frame up to the one
    /// that finishes its commit. Prints what each cost, CPU and GPU.
    pub(super) fn swap(&mut self, test: &str, seam: &str) {
        self.frame(Phase::Commit, |app| {
            assert!(app.swap_through_seam(seam), "a level is held at `{seam}`");
        });
        let swap_frame = self.frames.len() - 1;
        let deadline = Instant::now() + APP_LOAD_TIMEOUT;
        while self.app.swap_under_way().is_some() {
            assert!(Instant::now() < deadline, "the stepper never finished");
            self.frame(Phase::Stepper, |_| {});
        }

        let ended = self.app.level_loads.test.ended_swap.take();
        let swap = ended.expect("the swap's own report");
        assert_eq!(swap.stopped_by, None, "nothing ended the level");
        print_commit_stages(&swap.swap_frame_stages);
        println!(
            "{test}: swap frame {:.2} ms of commit work; {} stepper frame(s), the slowest {:.2} \
             ms, the slowest stage {:?}; {} late spawn(s), {} incomplete entries",
            ms(swap.swap_frame),
            swap.stepper_frames,
            ms(swap.slowest_frame),
            swap.slowest_stage,
            swap.late_spawns,
            swap.incomplete_entries,
        );
        for (index, frame) in self.frames[swap_frame..].iter().enumerate() {
            let what = match index {
                0 => "swap frame".to_string(),
                nth => format!("stepper frame {nth}"),
            };
            // The stepper runs ahead of the load's poll, the swap in the verb.
            // In play a swap runs earlier, in the request drain; the order of
            // what a frame does is otherwise the same.
            println!(
                "  {what}: commit work {:.2} ms, cpu {:.2} ms, gpu {:.2} ms",
                frame.verb + frame.poll,
                frame.cpu,
                frame.gpu,
            );
        }
        self.print_worst_of_the_swap(test);
    }
}
