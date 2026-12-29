//! What the frame cost rig keeps of each frame, and how it prints a run.
//! See: context/lib/rendering_pipeline.md §12

use std::io::Write as _;
use std::time::Duration;

use postretro_stage_timing::StageSet;
use serde::{Serialize, Serializer};

use super::Rig;
use crate::cpu_timing::FrameStage;
use crate::render::LevelBuildPart;

/// What a rig frame leaves out of a windowed one, and what it adds. Printed
/// with every report.
const NOT_A_WINDOWED_FRAME: &str = "\
  left out: the surface request, the present, the resolve to the display, the UI layers and
    debug overlays; the redraw's window, preference and reload polls; drawing particles and
    other billboards, the first-person weapon and the pose an interrupted animation fades
    from; sound, a commit's level sounds included; the network
  added: a walk of a held level that was loaded through no seam; the player healed, and
    pinned where a run names a place; CPU stage timing, on; one fixed tick a frame, whatever
    the last one took
  differs: a frame waits for its own GPU work, so none overlaps the next on the GPU";

pub(super) const STAGES: usize = <FrameStage as StageSet>::ALL.len();

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Phase {
    /// The running level alone, its streaming still.
    Alone,
    /// The load's stages run.
    Stages,
    /// The one frame its bundle is ready on.
    Ready,
    /// Held, its settle set incomplete.
    Settling,
    /// Held, its settle set resident.
    Held,
    /// A lightmap or mask pool of the running level changes size.
    LightmapResize,
    /// Its SH pools do.
    ShResize,
    /// The one frame that commits and first draws it.
    Commit,
    /// A swap's frames after it, up to the one that finishes the commit.
    Stepper,
    /// From there to the first frame that ticks, which runs every NPC whole.
    FirstTick,
    /// The frames after those.
    After,
    /// Frames that commit nothing, their CPU held as long as the commit's.
    LateDraw,
    /// The frame after a commit frame, made to recompose every resident SH row:
    /// what a whole level's compose costs with none of a first draw's work.
    EarlyRecompose,
    /// Frames between recomposing ones, then the ones that recompose every
    /// resident row.
    Steady,
    Recompose,
    /// Both again with no pacing, so the GPU has no idle time to clock down in.
    UnpacedSteady,
    UnpacedRecompose,
    /// The frame after one that drew nothing, no row made stale: what the two
    /// below stand on. At the spawn, then at the seam.
    AfterSkip,
    AfterSkipAtSeam,
    /// That frame with every resident row stale, composing what its view
    /// samples.
    ComposeView,
    /// That frame composing the seam's own cells and no more of its view.
    ComposeSeam,
    /// Frames in which the lights in view fade to their live shadows.
    Fade,
    /// Frames that bring a level back to rest between two measured ones.
    CatchUp,
}

/// One frame's costs in milliseconds, and what it did.
#[derive(Debug, Clone, Serialize)]
pub(super) struct FrameCost {
    /// Which of the run's commits it belongs to: 0 in a run that counts none.
    pub(super) crossing: u32,
    pub(super) phase: Phase,
    /// From the previous frame's start: over a frame's length, the frame before
    /// ran past its slot.
    pub(super) interval: f64,
    /// Starting or committing the load, on the frame that does.
    pub(super) verb: f64,
    /// The retirement poll, the request drain and the load's own poll.
    pub(super) poll: f64,
    /// Naming the cells the held level settles on, a walk of it included where
    /// it was loaded through no seam.
    pub(super) settle: f64,
    /// The seam policy's step, the fit guard's weighing in it.
    pub(super) seam: f64,
    /// What the run submits apart from the draw, and any wait for it: right
    /// after the verb, then after render prep.
    pub(super) apart: [f64; 2],
    /// That weighing alone, done once more after the frame where it can change
    /// nothing.
    pub(super) weigh: Option<f64>,
    /// Both levels' lightmap and probe drains and the running level's SH drain.
    pub(super) streaming: f64,
    /// The held level's demand and offers, inside its share of that step.
    pub(super) beside_begin: f64,
    /// The recorded frame up to its submit.
    pub(super) draw: f64,
    /// The whole frame up to its submit.
    pub(super) cpu: f64,
    /// From its submit until the GPU finished it.
    pub(super) gpu: f64,
    /// What it drew at.
    pub(super) extent: (u32, u32),
    /// SH rows its compose covered: indirect, static direct, animated direct.
    pub(super) rows: [u64; 3],
    /// Skinned meshes collected for its draw.
    pub(super) meshes: usize,
    /// What its draw did for shadows ([`postretro_renderer::ShadowWork`]).
    pub(super) lights_promoted: u32,
    pub(super) static_shadow_maps: u32,
    pub(super) dynamic_shadow_maps: u32,
    pub(super) live_shadow_maps: u32,
    pub(super) shadow_world_walks: u32,
    /// Clusters and blocks the running level drew without their data.
    pub(super) sh_misses: u32,
    pub(super) lightmap_misses: u32,
    /// The frame's own stages, by [`FrameStage`]; fixed ticks as a count.
    #[serde(serialize_with = "by_label")]
    pub(super) stages: [f64; STAGES],
    /// The parts of a load whose last write was submitted since the frame before
    /// this one ended.
    pub(super) uploads: Vec<UploadSpan>,
    /// Each pass the GPU ran, under `POSTRETRO_GPU_TIMING=1`; else empty.
    pub(super) passes: Vec<(&'static str, f32)>,
}

/// One part of a load on the upload thread, in milliseconds from its frame's
/// start; under 0 is before it. Its GPU work is over by the end of the first
/// frame submitted after `submitted`: each waits for all the GPU was given.
#[derive(Debug, Clone, Serialize)]
pub(super) struct UploadSpan {
    #[serde(serialize_with = "by_name")]
    pub(super) part: LevelBuildPart,
    pub(super) started: f64,
    /// Its last submit, where its job ends.
    pub(super) submitted: f64,
}

fn by_name<S: Serializer>(part: &LevelBuildPart, out: S) -> Result<S::Ok, S::Error> {
    out.collect_str(&format_args!("{part:?}"))
}

fn by_label<S: Serializer>(stages: &[f64; STAGES], out: S) -> Result<S::Ok, S::Error> {
    let labels = FrameStage::ALL.iter().map(|stage| stage.label());
    out.collect_map(labels.zip(stages))
}

pub(super) fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1e3
}

/// `values` at a share of the way up, 0 for none.
fn at(values: &mut [f64], share: f64) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let last = values.len().saturating_sub(1);
    let index = (last as f64 * share).round() as usize;
    values.get(index).copied().unwrap_or(0.0)
}

/// The time a commit took, `times` in the order they ran.
pub(super) fn print_commit_stages(times: &[(&'static str, Duration)]) {
    let total: Duration = times.iter().map(|(_, time)| *time).sum();
    println!("  the commit's CPU by stage, {:.2} ms in all:", ms(total));
    for (stage, time) in times {
        println!("    {:>8.3} ms  {stage}", ms(*time));
    }
}

/// A printed column: its name, and what it reads from a frame.
type Column<'a> = (&'a str, &'a dyn Fn(&FrameCost) -> f64);

impl Rig {
    /// The current crossing's frames, all of them in a run that counts none.
    fn filed(&self) -> impl Iterator<Item = &FrameCost> {
        self.filed_under(self.crossing)
    }

    fn filed_under(&self, crossing: u32) -> impl Iterator<Item = &FrameCost> {
        let frames = self.frames.iter();
        frames.filter(move |frame| frame.crossing == crossing)
    }

    fn of(&self, phase: Phase) -> impl Iterator<Item = &FrameCost> {
        self.filed().filter(move |frame| frame.phase == phase)
    }

    /// The middle of `phase`'s frames.
    fn middle(&self, phase: Phase, read: impl Fn(&FrameCost) -> f64) -> f64 {
        at(&mut self.of(phase).map(read).collect::<Vec<_>>(), 0.5)
    }

    /// The middle of `phase`'s GPU times on one crossing.
    fn middle_gpu(&self, crossing: u32, phase: Phase) -> f64 {
        let frames = self.filed_under(crossing);
        let frames = frames.filter(|frame| frame.phase == phase);
        at(&mut frames.map(|frame| frame.gpu).collect::<Vec<_>>(), 0.5)
    }

    /// The most a frame of the swap may take, CPU and GPU each: one at 60 Hz.
    const LIMIT_MS: f64 = 16.7;

    /// The current crossing's worst CPU and GPU time over the swap frame and
    /// every stepper frame, and how many of those frames passed the limit.
    pub(super) fn print_worst_of_the_swap(&self, test: &str) {
        let frames: Vec<&FrameCost> = self
            .filed()
            .filter(|frame| matches!(frame.phase, Phase::Commit | Phase::Stepper))
            .collect();
        let gpu_with_copies = |frame: &FrameCost| {
            let copies = self.first_use.waits_for_copies().then_some(frame.apart[0]);
            frame.gpu + copies.unwrap_or(0.0)
        };
        // A wait for the copies is the GPU's time, not the frame's CPU work.
        let cpu = |frame: &FrameCost| frame.cpu + frame.gpu - gpu_with_copies(frame);
        type Read<'a> = &'a dyn Fn(&FrameCost) -> f64;
        let reads: [(&str, Read<'_>); 2] = [("CPU", &cpu), ("GPU", &gpu_with_copies)];
        for (what, read) in reads {
            let mut values: Vec<f64> = frames.iter().map(|frame| read(frame)).collect();
            let over = values.iter().filter(|&&ms| ms > Self::LIMIT_MS).count();
            println!(
                "{test} crossing {}: worst {what} {:.2} ms over the swap frame and {} stepper \
                 frame(s), {over} past {} ms",
                self.crossing,
                at(&mut values, 1.0),
                frames.len() - 1,
                Self::LIMIT_MS,
            );
        }
        if !self.first_use.waits_for_copies() {
            println!(
                "  the GPU figure leaves out what the early submit finished before the draw's"
            );
        }
    }

    /// How far `phase`'s GPU time stands over `base`'s, middle to middle, and
    /// the SH rows each composed.
    pub(super) fn print_gpu_over(&self, phase: Phase, base: Phase) {
        let gpu = |phase: Phase| self.middle(phase, |frame| frame.gpu);
        let rows = |phase: Phase| {
            [0usize, 1, 2].map(|pass| self.middle(phase, |cost| cost.rows[pass] as f64))
        };
        println!(
            "  {phase:?} over {base:?}: GPU {:.2} ms over {:.2}; rows, indirect / static direct / \
             animated direct, {:?} against {:?}",
            gpu(phase) - gpu(base),
            gpu(base),
            rows(phase),
            rows(base),
        );
    }

    /// What `phase`'s frames did apart from their draw, and how long it took.
    pub(super) fn print_apart(&self, phase: Phase, what: &str) {
        println!(
            "  {phase:?}: {what}, {:.2} ms right after the commit and {:.2} ms after render \
             prep; in its CPU time, not its GPU time",
            self.middle(phase, |frame| frame.apart[0]),
            self.middle(phase, |frame| frame.apart[1]),
        );
    }

    /// What `phase`'s draw did for shadows, zeros included.
    pub(super) fn print_shadows(&self, phase: Phase) {
        let middle =
            |read: fn(&FrameCost) -> u32| self.middle(phase, |frame| f64::from(read(frame)));
        println!(
            "  {phase:?}: {} lights promoted; cached shadow maps filled with static geometry, {} \
             of promoted lights and {} of dynamic ones; {} maps in use, {} walked for static \
             geometry",
            middle(|frame| frame.lights_promoted),
            middle(|frame| frame.static_shadow_maps),
            middle(|frame| frame.dynamic_shadow_maps),
            middle(|frame| frame.live_shadow_maps),
            middle(|frame| frame.shadow_world_walks),
        );
    }

    /// Every crossing's commit frame against its own late draws and the frames
    /// after it, by direction, the first crossing each way apart.
    pub(super) fn print_crossings(&self, test: &str, [there, back]: [&str; 2]) {
        println!("{test}: the commit frame's GPU ms on each crossing");
        for (first, [from, to]) in [(1, [there, back]), (2, [back, there])] {
            println!("  {from} to {to}:");
            let (mut over_after, mut over_late) = (Vec::new(), Vec::new());
            for crossing in (first..=self.crossing).step_by(2) {
                let gpu = |phase| self.middle_gpu(crossing, phase);
                let (commit, after, late) =
                    (gpu(Phase::Commit), gpu(Phase::After), gpu(Phase::LateDraw));
                println!(
                    "    crossing {crossing}: {commit:.2}; {:.2} over the frames after, {:.2} \
                     over the late draws",
                    commit - after,
                    commit - late,
                );
                if crossing != first {
                    over_after.push(commit - after);
                    over_late.push(commit - late);
                }
            }
            for (over, base) in [
                (&mut over_after, "the frames after"),
                (&mut over_late, "the late draws"),
            ] {
                if !over.is_empty() {
                    let [least, middle, most] = [0.0, 0.5, 1.0].map(|share| at(over, share));
                    println!(
                        "    past the first, x{}: {middle:.2} over {base}, {least:.2} to {most:.2}",
                        over.len(),
                    );
                }
            }
        }
    }

    pub(super) fn report(&self, test: &str, maps: &str) {
        println!("{test} {maps}: ms, p50 / p95 / p99 / max");
        println!("{NOT_A_WINDOWED_FRAME}");
        if self.dropped_requests > 0 {
            let dropped = self.dropped_requests;
            println!("  {dropped} frames asked for a level change, which was dropped");
        }
        let mut phases: Vec<Phase> = Vec::new();
        for frame in self.filed() {
            if !phases.contains(&frame.phase) {
                phases.push(frame.phase);
            }
        }
        for phase in phases {
            let column = |name: &str, read: &dyn Fn(&FrameCost) -> f64| {
                let mut values: Vec<f64> = self.of(phase).map(read).collect();
                let [p50, p95, p99, max] =
                    [0.5, 0.95, 0.99, 1.0].map(|share| at(&mut values, share));
                (max > 0.0).then(|| format!("{name} {p50:.2}/{p95:.2}/{p99:.2}/{max:.2}"))
            };
            let columns: [Column<'_>; 20] = [
                ("cpu", &|frame| frame.cpu),
                ("gpu", &|frame| frame.gpu),
                ("verb", &|frame| frame.verb),
                ("poll", &|frame| frame.poll),
                ("held settle", &|frame| frame.settle),
                ("seam", &|frame| frame.seam),
                ("apart after verb", &|frame| frame.apart[0]),
                ("apart after prep", &|frame| frame.apart[1]),
                ("streaming", &|frame| frame.streaming),
                ("beside begin", &|frame| frame.beside_begin),
                ("draw", &|frame| frame.draw),
                ("rows", &|frame| frame.rows.iter().sum::<u64>() as f64),
                ("meshes", &|frame| frame.meshes as f64),
                ("lights promoted", &|frame| f64::from(frame.lights_promoted)),
                ("static shadow maps", &|frame| {
                    f64::from(frame.static_shadow_maps)
                }),
                ("dynamic shadow maps", &|frame| {
                    f64::from(frame.dynamic_shadow_maps)
                }),
                ("live shadow maps", &|frame| {
                    f64::from(frame.live_shadow_maps)
                }),
                ("shadow walks", &|frame| f64::from(frame.shadow_world_walks)),
                ("sh misses", &|frame| f64::from(frame.sh_misses)),
                ("lightmap misses", &|frame| f64::from(frame.lightmap_misses)),
            ];
            let columns = columns.map(|(name, read)| column(name, read));
            let stages = FrameStage::ALL.iter().map(|stage| {
                let index = stage.index();
                column(stage.label(), &move |frame| frame.stages[index])
            });
            println!(
                "  {phase:?} x{}: {}\n    stages: {}",
                self.of(phase).count(),
                columns
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" | "),
                stages.flatten().collect::<Vec<_>>().join(" | "),
            );
        }
        if let Some(path) = std::env::var_os("POSTRETRO_FRAME_COST_OUT") {
            let mut out = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .expect("the output opens");
            for frame in self.filed() {
                let line = serde_json::to_string(frame).expect("a frame serializes");
                writeln!(out, "{line}").expect("the output takes a line");
            }
        }
    }
}
