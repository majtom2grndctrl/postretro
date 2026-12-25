//! `text_shadow_stages`: what a shadow adds to the frame thread by stage, with
//! the raster worker and without it, on an idle machine and beside busy
//! threads. It also times text without shadows, with the letter atlas starting
//! large and starting as glyphon makes it.
//!
//! See: context/lib/rendering_pipeline.md §12

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use super::rig::{Bench, FORMAT, added, cores, ms, spread};
use super::{SHADOW, SIZE_NUDGE};
use crate::render::ui::UiPass;
use crate::render::ui::text_shadow::Stage;
use crate::render::ui::text_test_fixtures::{Screen, text};

/// One frame by stage, in ms of the frame thread's wall time.
struct StagedFrame {
    total: f64,
    gpu: f64,
    stages: Vec<f64>,
    worker_busy: f64,
    by_worker: usize,
    by_frame: usize,
}

const STAGES: [(&str, Stage); 7] = [
    ("shape", Stage::Shape),
    ("gather and hand over", Stage::Gather),
    ("glyphon prepare", Stage::Prepare),
    ("join: letters drawn here", Stage::Join),
    ("place: atlas and instances", Stage::Place),
    ("pages: copy coverage", Stage::Pages),
    ("record passes and uploads", Stage::Record),
];
/// The parts of a frame outside the probe's reach.
const REST: [&str; 3] = ["rest of encode", "finish", "submit"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Arm {
    NoShadow,
    Worker,
    NoWorker,
}

impl Bench {
    /// `screen` on its first frame, every letter new to the atlases, once the raster worker
    /// has parked as it does between frames.
    fn staged_first_frame(&mut self, screen: Screen, arm: Arm) -> StagedFrame {
        let shadow = (arm != Arm::NoShadow).then_some(SHADOW);
        let mut pass = UiPass::new(&self.ctx.device, &self.ctx.queue, FORMAT);
        pass.text_for_test()
            .shadows_for_test()
            .use_worker_for_test(arm == Arm::Worker);
        // Warm the pipelines, the retained buffers and the worker's fonts.
        for _ in 0..2 {
            self.font_size += SIZE_NUDGE;
            self.draw(
                &mut pass,
                Screen::Hud40.texts(self.font_size + 40.0, 0, shadow),
            );
        }
        if arm == Arm::Worker {
            let shadows = pass.text_for_test().shadows_for_test();
            shadows.wait_until_worker_idle_for_test();
        }
        std::thread::sleep(Duration::from_millis(5));

        self.font_size += SIZE_NUDGE;
        let texts = screen.texts(self.font_size, 0, shadow);
        let (sample, _, _) = self.draw(&mut pass, texts);
        let shadows = pass.text_for_test().shadows_for_test();
        if arm == Arm::Worker {
            shadows.wait_until_worker_idle_for_test();
        }
        let mut stages = STAGES
            .map(|(_, stage)| ms(shadows.probe.spent(stage)))
            .to_vec();
        let rest = ms(sample.encode) - stages.iter().sum::<f64>();
        stages.extend([rest, ms(sample.finish), ms(sample.submit)]);
        let tally = shadows.tally_for_test();
        StagedFrame {
            total: ms(sample.frame_thread()),
            gpu: ms(sample.gpu()),
            stages,
            worker_busy: ms(tally.worker_busy()),
            by_worker: tally.by_worker,
            by_frame: tally.by_frame,
        }
    }

    /// Prints the table and returns the median CPU and GPU time a shadow adds
    /// with the worker.
    fn report_stages(&mut self, name: &str, screen: Screen, rounds: usize) -> (f64, f64) {
        const ARMS: [Arm; 3] = [Arm::NoShadow, Arm::Worker, Arm::NoWorker];
        let mut frames: [Vec<StagedFrame>; 3] = Default::default();
        for round in 0..rounds {
            // Rotate which arm goes first.
            for turn in 0..ARMS.len() {
                let arm = (round + turn) % ARMS.len();
                frames[arm].push(self.staged_first_frame(screen, ARMS[arm]));
            }
        }
        let [plain, worker, inline] = &frames;
        let column = |frames: &[StagedFrame], cost: &dyn Fn(&StagedFrame) -> f64| {
            let costs = |frames: &[StagedFrame]| frames.iter().map(cost).collect::<Vec<_>>();
            added(&costs(frames), &costs(plain))
        };
        println!("== {name}: {rounds} samples per arm");
        println!("  {:<44}{:<28}WITHOUT IT", "", "WITH THE WORKER");
        let row = |what: &str, cost: &dyn Fn(&StagedFrame) -> f64| {
            let cell = |[low, mid, high]: [f64; 3]| format!("{mid:7.3} ({low:.3} to {high:.3})");
            println!(
                "  {what:<44}{:<28}{}",
                cell(column(worker, cost)),
                cell(column(inline, cost))
            );
        };
        row("FRAME THREAD, TIME ADDED (limit 1 ms)", &|f| f.total);
        let labels = STAGES.iter().map(|(label, _)| label).chain(&REST);
        for (index, label) in labels.enumerate() {
            row(&format!("  {label}"), &|f| f.stages[index]);
        }
        row("GPU TIME ADDED (limit 1 ms)", &|f| f.gpu);
        let median = |cost: &dyn Fn(&StagedFrame) -> f64| spread(worker.iter().map(cost).collect());
        let [low, busy, high] = median(&|f| f.worker_busy);
        println!("  worker thread, busy: {busy:.3} ms ({low:.3} to {high:.3})");
        println!(
            "  letters drawn by the worker {}, by the frame thread {}; without it {}",
            median(&|f| f.by_worker as f64)[1],
            median(&|f| f.by_frame as f64)[1],
            inline[0].by_frame,
        );
        let median_added = |cost: &dyn Fn(&StagedFrame) -> f64| column(worker, cost)[1];
        (median_added(&|f| f.total), median_added(&|f| f.gpu))
    }

    /// `screen` without shadows on its first frame, in a pass whose letter
    /// atlas holds next to nothing. Returns the frame thread's time, and
    /// glyphon's share of it.
    fn first_text_frame(&mut self, screen: Screen, small_atlas: bool) -> [f64; 2] {
        let mut pass = UiPass::new(&self.ctx.device, &self.ctx.queue, FORMAT);
        if small_atlas {
            pass.text_for_test().start_letter_atlas_small_for_test(
                &self.ctx.device,
                &self.ctx.queue,
                FORMAT,
            );
        }
        // Warm the pipelines and buffers on one letter.
        for _ in 0..2 {
            self.font_size += SIZE_NUDGE;
            self.draw(&mut pass, vec![text("A", [120.0, 120.0], self.font_size)]);
        }
        std::thread::sleep(Duration::from_millis(5));
        self.font_size += SIZE_NUDGE;
        let texts = screen.texts(self.font_size, 0, None);
        let (sample, _, _) = self.draw(&mut pass, texts);
        let shadows = pass.text_for_test().shadows_for_test();
        [
            ms(sample.frame_thread()),
            ms(shadows.probe.spent(Stage::Prepare)),
        ]
    }

    fn report_first_text(&mut self, name: &str, screen: Screen, rounds: usize) {
        let (mut small, mut large) = (Vec::new(), Vec::new());
        for round in 0..rounds {
            let small_first = round % 2 == 0;
            for small_atlas in [small_first, !small_first] {
                let frame = self.first_text_frame(screen, small_atlas);
                if small_atlas { &mut small } else { &mut large }.push(frame);
            }
        }
        println!("== {name}, no shadow, idle machine: {rounds} samples per arm");
        println!("  {:<44}{:<28}ATLAS STARTS LARGE", "", "ATLAS STARTS SMALL");
        for (index, label) in ["frame thread, whole text frame", "  glyphon prepare"]
            .into_iter()
            .enumerate()
        {
            let cell = |frames: &[[f64; 2]]| {
                let [low, mid, high] = spread(frames.iter().map(|f| f[index]).collect());
                format!("{mid:7.3} ({low:.3} to {high:.3})")
            };
            println!("  {label:<44}{:<28}{}", cell(&small), cell(&large));
        }
    }
}

/// Run `body` beside `count` threads that never yield.
fn beside_busy_threads(count: usize, body: impl FnOnce()) {
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..count {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        body();
        stop.store(true, Ordering::Relaxed);
    });
}

#[test]
#[ignore = "measurement: the frame thread's shadow cost by stage, with and without the raster worker"]
fn text_shadow_stages() {
    let Some(mut bench) = Bench::new("text_shadow_stages") else {
        return;
    };
    println!("  ms added over the same screen without shadows, unless a table says otherwise");
    println!(
        "  median (p10 to p90); a first frame of letters never drawn before; the worker parks"
    );
    println!("  between frames; time is wall time, so beside busy threads it includes preemption");
    let screens = [
        ("40 letters", Screen::Hud40, 40),
        ("300 distinct letters", Screen::Distinct300, 30),
    ];
    let mut verdict = (0.0, 0.0);
    for (name, screen, rounds) in screens {
        let idle = bench.report_stages(&format!("{name}, idle machine"), screen, rounds);
        if screen == Screen::Hud40 {
            verdict = idle;
        }
        let busy = cores() - 1;
        beside_busy_threads(busy, || {
            bench.report_stages(&format!("{name}, {busy} busy threads"), screen, rounds);
        });
        bench.report_first_text(name, screen, rounds);
    }
    bench.verdict(verdict.0, verdict.1);
}
