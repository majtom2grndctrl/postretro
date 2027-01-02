// Two loads' lanes on the one stream thread: whose queued work goes first, at a rank read live, what a resize step waited on raises, and what a closed lane leaves the other.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use std::sync::{Arc, Mutex};

use super::*;
use crate::render::stream_thread::LaneRank;

type Log = Arc<Mutex<Vec<&'static str>>>;

/// A job that logs its name as its build starts.
struct Named {
    name: &'static str,
    log: Log,
    /// Logs as the job drops, built or not.
    dropped: Option<Log>,
    build: Option<Box<TestJob>>,
}

impl StreamJob for Named {
    fn build(mut self: Box<Self>, scratch: Vec<u8>) -> Result<BuiltBatch, String> {
        self.log.lock().unwrap().push(self.name);
        let build = self.build.take().expect("built once");
        build.build(scratch)
    }
}

impl Drop for Named {
    fn drop(&mut self) {
        if let Some(dropped) = &self.dropped {
            dropped.lock().unwrap().push(self.name);
        }
    }
}

struct Rig {
    ctx: GpuCtx,
    thread: StreamThread,
    queue: UploadQueue,
    target: wgpu::Buffer,
    log: Log,
}

const BOUND: SliceBound = SliceBound {
    bytes: 1 << 20,
    copies: 1024,
};

impl Rig {
    fn new(test: &str) -> Option<Self> {
        let ctx = gpu_or_skip(test)?;
        let thread = StreamThread::spawn(ctx.device.clone()).expect("spawn the stream thread");
        let queue = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
        let target = writable(&ctx);
        Some(Self {
            ctx,
            thread,
            queue,
            target,
            log: Log::default(),
        })
    }

    fn lane(&self, rank: &LaneRank) -> StreamLanding<u32> {
        let lane = self.thread.open_lane(
            StagingPool::new(&self.ctx.device),
            BOUND,
            "stream rank proof",
            postretro_memory::HostRow::new("stream rank proof", "lane scratch"),
            rank,
        );
        StreamLanding::new(Some(lane), BOUND, MarkSite::ShUploads)
    }

    fn named(&self, name: &'static str, dropped: Option<&Log>) -> Box<Named> {
        Box::new(Named {
            name,
            log: Arc::clone(&self.log),
            dropped: dropped.cloned(),
            build: Some(job(&self.target, vec![record(0, 1, 256)], vec![])),
        })
    }

    fn request(&self, lane: &mut StreamLanding<u32>, name: &'static str) {
        lane.request(Some(self.named(name, None)), 0).unwrap();
    }

    /// Queue on `lane` a build that starts now and runs until the sender
    /// answers.
    fn hold(&self, lane: &mut StreamLanding<u32>) -> mpsc::Sender<()> {
        let (started, started_rx) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let held = Box::new(TestJob {
            target: self.target.clone(),
            writes: vec![record(0, 1, 256)],
            naming: Vec::new(),
            behaviour: Behaviour::Hold {
                started,
                release: release_rx,
            },
        });
        lane.request(Some(held), 9).unwrap();
        started_rx.recv().expect("the held build started");
        release
    }

    fn run_all(&self, release: mpsc::Sender<()>) -> Vec<&'static str> {
        release.send(()).unwrap();
        wait_idle(&self.thread);
        self.log.lock().unwrap().clone()
    }
}

fn running() -> LaneRank {
    let rank = LaneRank::default();
    rank.set_running(true);
    rank
}

// The build running finishes, whoever's it is. Then the running level's
// queued work goes ahead of all of a load's beside it, though sent after; and
// each lane keeps its own order, handed-off work among its builds.
#[test]
fn the_running_levels_queued_work_goes_first_and_each_lane_keeps_its_order() {
    let Some(rig) =
        Rig::new("the_running_levels_queued_work_goes_first_and_each_lane_keeps_its_order")
    else {
        return;
    };
    let (a_rank, b_rank) = (running(), LaneRank::default());
    let (mut a, mut a2) = (rig.lane(&a_rank), rig.lane(&a_rank));
    let mut b = rig.lane(&b_rank);
    let release = rig.hold(&mut b);
    rig.request(&mut b, "b1");
    rig.request(&mut a, "a1");
    let log = Arc::clone(&rig.log);
    a.hand_off(Box::new(move || log.lock().unwrap().push("a work")))
        .unwrap();
    rig.request(&mut a2, "other a lane");
    rig.request(&mut a, "a2");
    let log = Arc::clone(&rig.log);
    b.hand_off(Box::new(move || log.lock().unwrap().push("b work")))
        .unwrap();
    rig.request(&mut b, "b2");
    assert_eq!(
        rig.run_all(release),
        ["a1", "a work", "other a lane", "a2", "b1", "b work", "b2"]
    );
    let landed = b
        .land(Some(&rig.queue), LandingPolicy::Bounded, true)
        .unwrap();
    assert_eq!(
        landed,
        [9, 0, 0],
        "the held build finished and landed first"
    );
}

// A commit ranks up what is already queued, on the lanes it is queued on.
#[test]
fn a_rank_set_while_work_waits_reorders_it_in_place() {
    let Some(rig) = Rig::new("a_rank_set_while_work_waits_reorders_it_in_place") else {
        return;
    };
    let (a_rank, b_rank) = (running(), LaneRank::default());
    let (mut a, mut b) = (rig.lane(&a_rank), rig.lane(&b_rank));
    let release = rig.hold(&mut a);
    rig.request(&mut a, "a");
    rig.request(&mut b, "b");
    b_rank.set_running(true);
    a_rank.set_running(false);
    assert_eq!(rig.run_all(release), ["b", "a"]);
}

// The step's lane cannot build it without what it follows; nothing else of
// that load's moves up, the step's own lane included.
#[test]
fn a_raised_request_takes_what_its_lane_sent_before_it_and_nothing_after() {
    let Some(rig) =
        Rig::new("a_raised_request_takes_what_its_lane_sent_before_it_and_nothing_after")
    else {
        return;
    };
    let (a_rank, b_rank) = (running(), LaneRank::default());
    let mut a = rig.lane(&a_rank);
    let (mut b, mut b_other) = (rig.lane(&b_rank), rig.lane(&b_rank));
    let release = rig.hold(&mut a);
    rig.request(&mut a, "a1");
    rig.request(&mut b_other, "b other lane");
    rig.request(&mut b, "b install ahead");
    let log = Arc::clone(&rig.log);
    b.hand_off(Box::new(move || log.lock().unwrap().push("b work ahead")))
        .unwrap();
    rig.request(&mut b, "b step");
    rig.request(&mut b, "b install behind");
    rig.request(&mut a, "a2");
    b.raise_through(|number, _| number == 2);
    assert_eq!(
        rig.run_all(release),
        [
            "b install ahead",
            "b work ahead",
            "b step",
            "a1",
            "a2",
            "b other lane",
            "b install behind"
        ]
    );
}

// Raised twice over, by its number among those still out; then not at all.
#[test]
fn a_raise_reads_live_and_ends_when_told() {
    let Some(rig) = Rig::new("a_raise_reads_live_and_ends_when_told") else {
        return;
    };
    let (mut a, mut b) = (rig.lane(&running()), rig.lane(&LaneRank::default()));
    rig.request(&mut b, "b landed");
    wait_idle(&rig.thread);
    b.land(Some(&rig.queue), LandingPolicy::Bounded, true)
        .unwrap();
    let release = rig.hold(&mut a);
    for name in ["b2", "b3"] {
        rig.request(&mut b, name);
    }
    rig.request(&mut a, "a");
    b.raise_through(|number, _| number <= 3);
    b.raise_through(|number, _| number == 2);
    assert_eq!(rig.run_all(release), ["b landed", "b2", "a", "b3"]);

    rig.log.lock().unwrap().clear();
    let release = rig.hold(&mut a);
    rig.request(&mut b, "b4");
    rig.request(&mut a, "a");
    b.raise_through(|_, _| true);
    b.raise_through(|_, _| false);
    assert_eq!(rig.run_all(release), ["a", "b4"]);
}

// P78: the running level unloads with batches queued. They drop unbuilt, on
// the thread, and the load beside it builds on: one queued before them, one
// queued after the close.
#[test]
fn a_closed_lanes_queued_builds_drop_unbuilt_and_the_other_loads_go_on() {
    let Some(rig) = Rig::new("a_closed_lanes_queued_builds_drop_unbuilt_and_the_other_loads_go_on")
    else {
        return;
    };
    let dropped = Log::default();
    let mut a = rig.lane(&running());
    let mut b = rig.lane(&LaneRank::default());
    let release = rig.hold(&mut b);
    rig.request(&mut b, "b1");
    for name in ["a1", "a2"] {
        a.request(Some(rig.named(name, Some(&dropped))), 0).unwrap();
    }
    drop(a);
    assert!(
        dropped.lock().unwrap().is_empty(),
        "not on the frame thread"
    );
    rig.request(&mut b, "b2");
    assert_eq!(
        rig.run_all(release),
        ["b1", "b2"],
        "none of the closed lane's"
    );
    assert_eq!(*dropped.lock().unwrap(), ["a1", "a2"]);
    let landed = b
        .land(Some(&rig.queue), LandingPolicy::Bounded, true)
        .unwrap();
    assert_eq!(landed.len(), 3);
    rig.thread.wait_parked();
}

// Regression: a level left behind keeps its lanes open until it is freed, and
// its queued builds went ahead of the level entered.
#[test]
fn a_left_levels_queued_builds_drop_unbuilt_while_its_lane_stands() {
    let Some(rig) = Rig::new("a_left_levels_queued_builds_drop_unbuilt_while_its_lane_stands")
    else {
        return;
    };
    let dropped = Log::default();
    let (a_rank, b_rank) = (running(), LaneRank::default());
    let (mut a, mut b) = (rig.lane(&a_rank), rig.lane(&b_rank));
    let release = rig.hold(&mut a);
    for name in ["a1", "a2"] {
        a.request(Some(rig.named(name, Some(&dropped))), 0).unwrap();
    }
    let log = Arc::clone(&rig.log);
    a.hand_off(Box::new(move || log.lock().unwrap().push("a work")))
        .unwrap();
    rig.request(&mut b, "b");
    a_rank.leave();
    b_rank.set_running(true);
    assert_eq!(rig.run_all(release), ["b", "a work"]);
    assert_eq!(*dropped.lock().unwrap(), ["a1", "a2"]);
    let landed = a
        .land(Some(&rig.queue), LandingPolicy::Bounded, true)
        .unwrap();
    assert!(landed.is_empty(), "nor does the build it was left in land");
}
