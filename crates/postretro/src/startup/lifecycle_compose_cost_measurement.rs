//! What an SH compose costs alone: every resident row, what a view samples, or
//! a seam's own cells, on a level that has already drawn.
//!
//! A row composes when it is stale and the frame's cells sample it. So a frame
//! that draws nothing leaves every resident row stale, and the next composes
//! the cells it is given. It is compared with a frame after one that drew
//! nothing and staled no row, since the GPU idles through either. Animated
//! rows, and those a mesh or a mover stands in, compose in both.
//! See: context/lib/rendering_pipeline.md §4

use super::*;

/// The level's first seamless seam with cells of its own: its name, those
/// cells, and a place to see from in one of them.
fn seam_cells(app: &App) -> Option<(String, Vec<u32>, PresentedPose)> {
    let level = app.level.as_ref()?;
    let windows = level.seam_windows.as_ref()?;
    level
        .seams
        .seams
        .iter()
        .enumerate()
        .find_map(|(index, seam)| {
            let cells = &windows.record_for(index)?.seam_cells;
            let position = cells.iter().find_map(|&cell| {
                let (min, max) = level.cell_bounds(cell as usize)?;
                let middle = (min + max) * 0.5;
                (level.locate_cell(middle) == cell as usize).then_some(middle)
            })?;
            let stand = PresentedPose {
                position,
                yaw: 0.0,
                pitch: 0.0,
            };
            Some((seam.name.clone(), cells.clone(), stand))
        })
}

impl Rig {
    fn force_compose(&mut self, force: bool) {
        let renderer = self.app.renderer.as_mut().unwrap();
        renderer.set_force_full_resident_sh_compose(force);
    }

    /// One frame that recomposes every resident SH row. `verb` as in
    /// [`Rig::frame`].
    pub(super) fn recompose_with(&mut self, phase: Phase, verb: impl FnOnce(&mut App)) {
        self.force_compose(true);
        self.frame(phase, verb);
        self.force_compose(false);
    }

    fn recompose(&mut self, phase: Phase) {
        self.recompose_with(phase, |_| {});
    }

    /// The frame after one that drew nothing: under `base` with no row staled,
    /// then under `phase` with every resident row stale and `cells` alone
    /// composed, the frame's own where it names none.
    fn compose_rounds(&mut self, base: Phase, phase: Phase, cells: Option<&[u32]>) {
        for _ in 0..RECOMPOSE_ROUNDS {
            self.skipped_frame();
            self.frame(base, |_| {});
            self.frames(Phase::CatchUp, RECOMPOSE_GAP);

            self.force_compose(true);
            self.skipped_frame();
            self.force_compose(false);
            let instead = DrawInstead {
                composed_cells: cells,
                ..DrawInstead::default()
            };
            self.frame_drawing(phase, instead, |_| {});
            // The rows it left stale owe the frames after it nothing.
            self.recompose(Phase::CatchUp);
            self.frames(Phase::CatchUp, RECOMPOSE_GAP);
        }
        self.print_gpu_over(phase, base);
    }
}

#[test]
#[ignore = "measurement helper; baked dev maps, release, a quiet machine"]
fn first_compose_cost() {
    let test = "first_compose_cost";
    let Some((names, cases)) = maps("campaign-test") else {
        return;
    };
    for (name, case) in names.split(',').zip(&cases) {
        let Some(mut rig) = Rig::new(test) else {
            return;
        };
        println!("{test} {name}:");
        rig.enter(case);
        rig.frame(Phase::Commit, |_| {});
        rig.recompose(Phase::EarlyRecompose);
        rig.frames(Phase::After, AFTER_FRAMES);
        let entered = std::mem::take(&mut rig.frames);
        rig.run_until_still();
        rig.frames = entered;
        for (paced, steady, recompose) in [
            (true, Phase::Steady, Phase::Recompose),
            (false, Phase::UnpacedSteady, Phase::UnpacedRecompose),
        ] {
            rig.paced = paced;
            rig.frames(steady, STILL_FRAMES);
            for _ in 0..RECOMPOSE_ROUNDS {
                rig.recompose(recompose);
                rig.frames(steady, RECOMPOSE_GAP);
            }
            rig.print_gpu_over(recompose, steady);
        }
        rig.paced = true;
        rig.frames(Phase::CatchUp, STILL_FRAMES);
        rig.compose_rounds(Phase::AfterSkip, Phase::ComposeView, None);

        if let Some((seam, cells, stand)) = seam_cells(&rig.app) {
            println!(
                "  seam {seam:?}: {} cells of its own, seen from {:?}",
                cells.len(),
                stand.position
            );
            rig.stand = Some(stand);
            let measured = std::mem::take(&mut rig.frames);
            rig.run_until_still();
            rig.frames = measured;
            rig.compose_rounds(Phase::AfterSkipAtSeam, Phase::ComposeSeam, Some(&cells));
        } else {
            println!("  no seamless seam with cells of its own: only the view is priced");
        }
        rig.report(test, name);
    }
}
