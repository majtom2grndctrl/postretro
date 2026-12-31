// An over-limit frame's CPU by stage, taken from the frame's own CPU timer.
// See: context/lib/rendering_pipeline.md §12 (CPU Stage Timing)

use postretro_stage_timing::{FrameRecord, Sample, StageKind};
use serde::Serialize;

use crate::cpu_timing::{CpuFrameTimer, derived};

/// One 60 Hz frame. CPU work past it puts the frame's stages on its line.
const WORK_LIMIT_MS: f64 = 16.7;

/// What a line says of its frame's CPU stages.
#[derive(Debug)]
pub(super) enum CpuSplit {
    /// The frame kept the limit, or timed no work: the line says nothing.
    Unasked,
    /// `POSTRETRO_CPU_TIMING` is not `1`.
    TimerOff,
    /// The redraw returned before the frame's end, where its stages are added up.
    CutShort,
    Stages(Vec<StageTime>),
}

/// One stage that ran. A stage's time holds that of the stages it is parent to.
#[derive(Debug, Serialize)]
pub(super) struct StageTime {
    stage: &'static str,
    parent: Option<&'static str>,
    ms: f64,
}

impl CpuSplit {
    /// The split of the frame that just ended with `work_ms` of CPU work.
    /// Allocates only for a frame over the limit.
    pub(super) fn of(work_ms: Option<f64>, timer: &CpuFrameTimer) -> Self {
        if work_ms.is_none_or(|work| work <= WORK_LIMIT_MS) {
            return Self::Unasked;
        }
        match timer.last_frame() {
            _ if !timer.gate().is_enabled() => Self::TimerOff,
            None => Self::CutShort,
            Some(frame) => Self::Stages(work_stages(frame)),
        }
    }

    /// The line's `cpu`: whether the split is there, or why not.
    pub(super) fn word(&self) -> Option<&'static str> {
        match self {
            Self::Unasked => None,
            Self::TimerOff => Some("timer_off"),
            Self::CutShort => Some("cut_short"),
            Self::Stages(_) => Some("stages"),
        }
    }

    pub(super) fn stages(&self) -> Option<&[StageTime]> {
        match self {
            Self::Stages(stages) => Some(stages),
            _ => None,
        }
    }
}

/// Every stage of the frame's work, the time no stage claimed among them. The
/// ones with no parent sum to the work.
fn work_stages(frame: &FrameRecord) -> Vec<StageTime> {
    let is_wait = |label| label == derived::WAIT;
    let is_work = |sample: &&Sample| {
        sample.kind == StageKind::Time
            && !sample.aggregate
            && !is_wait(sample.label)
            && !sample.parent.is_some_and(is_wait)
    };
    let stages = frame.samples().iter().filter(is_work);
    stages
        .map(|sample| StageTime {
            stage: sample.label,
            parent: sample.parent,
            ms: sample.value as f64 / 1.0e6,
        })
        .collect()
}
