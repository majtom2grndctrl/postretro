//! The time a commit's work takes on this thread, by stage: one frame's at a
//! time.
//! See: context/lib/boot_sequence.md §3 (Swap in parts)

use std::time::{Duration, Instant};

/// Answers the time as a stage's work ends, named, or as anything else starts.
/// A test's makes a stage take as long as it says.
pub(crate) type StageClock = Box<dyn FnMut(Option<&'static str>) -> Instant>;

/// A stage's name and how long it took.
pub(super) type StageTime = (&'static str, Duration);

/// One frame's work on a commit, by the clock that measures all of them.
pub(super) struct CommitWatch {
    clock: StageClock,
    frame_began: Instant,
    /// When the work under way began.
    began: Instant,
    /// The clock's last answer.
    read: Instant,
    /// The frame's stages in order, a stage's units together.
    stages: Vec<StageTime>,
}

impl CommitWatch {
    /// The frame begins now.
    pub(super) fn new(mut clock: StageClock) -> Self {
        let now = clock(None);
        Self {
            clock,
            frame_began: now,
            began: now,
            read: now,
            stages: Vec::new(),
        }
    }

    pub(super) fn by_real_time() -> Self {
        Self::new(Box::new(|_| Instant::now()))
    }

    /// Another frame begins, having spent nothing.
    pub(super) fn begin_frame(&mut self) {
        self.begin_work();
        self.frame_began = self.began;
        self.stages.clear();
    }

    pub(super) fn begin_work(&mut self) {
        self.read = (self.clock)(None);
        self.began = self.read;
    }

    /// The work begun last was `stage`'s, and it is over: how long it took.
    pub(super) fn end_work(&mut self, stage: &'static str) -> Duration {
        self.read = (self.clock)(Some(stage));
        let took = self.read.duration_since(self.began);
        match self.stages.last_mut() {
            Some((last, time)) if *last == stage => *time += took,
            _ => self.stages.push((stage, took)),
        }
        took
    }

    /// When the frame's last work ended.
    pub(super) fn now(&self) -> Instant {
        self.read
    }

    /// What the frame spent on the commit so far.
    pub(super) fn spent(&self) -> Duration {
        self.read.duration_since(self.frame_began)
    }

    /// The frame's stages so far, each with its share of this frame alone.
    pub(super) fn stages(&self) -> &[StageTime] {
        &self.stages
    }

    /// The first of the frame's stages that took longest.
    pub(super) fn slowest(&self) -> Option<StageTime> {
        slower_of(self.stages.iter().copied())
    }
}

/// The first of `stages` that took longest.
pub(super) fn slower_of(stages: impl IntoIterator<Item = StageTime>) -> Option<StageTime> {
    stages
        .into_iter()
        .reduce(|slowest, stage| if stage.1 > slowest.1 { stage } else { slowest })
}
