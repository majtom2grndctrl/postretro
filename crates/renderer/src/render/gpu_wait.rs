// A bounded wait for the GPU, a background thread's or the one at a run's end: it polls and sleeps, and ends in an error, never a hang.
// See: context/lib/boot_sequence.md §2 (Upload thread, Stream thread)

use std::time::{Duration, Instant};

use super::GpuDevice;

/// How long a wait for the GPU sleeps between polls.
const RETURN_POLL: Duration = Duration::from_micros(200);
/// How long a wait for the GPU lasts before its caller fails: past any copy's
/// time, so only a GPU that stopped answering reaches it.
pub(super) const RETURN_LIMIT: Duration = Duration::from_secs(10);
/// The most one poll and its sleep count against the limit. A machine asleep
/// mid-wait wakes to one long step, which says nothing of the GPU.
const RETURN_STEP_LIMIT: Duration = Duration::from_millis(100);

/// What is left of one wait.
pub(super) struct Patience(pub(super) Duration);

impl Patience {
    /// Count `step` of waiting, and say whether the wait may go on.
    pub(super) fn outlasts(&mut self, step: Duration) -> bool {
        self.0 = self.0.saturating_sub(step.min(RETURN_STEP_LIMIT));
        !self.0.is_zero()
    }
}

/// Wait, never within a frame, until `arrived`: the frame thread need not
/// submit or poll for the GPU's progress to be seen here. An error of
/// `arrived`'s or a GPU that stopped answering ends the wait with an error,
/// never a hang; a lost device's poll panics into the caller's `catch_unwind`.
/// `awaited` names it in an error.
pub(super) fn wait_for_gpu(
    device: &GpuDevice,
    limit: Duration,
    awaited: &str,
    mut arrived: impl FnMut() -> Result<bool, String>,
) -> Result<(), String> {
    let mut patience = Patience(limit);
    let mut last = Instant::now();
    loop {
        device
            .poll(wgpu::PollType::Poll)
            .map_err(|error| format!("polling for a {awaited} failed: {error}"))?;
        if arrived()? {
            return Ok(());
        }
        let now = Instant::now();
        if !patience.outlasts(now - std::mem::replace(&mut last, now)) {
            return Err(format!("no {awaited} came back within {limit:?}"));
        }
        std::thread::sleep(RETURN_POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Regression: a machine asleep mid-wait failed a healthy load on waking.
    #[test]
    fn a_wait_survives_one_long_step_and_ends_after_enough_short_ones() {
        let mut patience = Patience(RETURN_LIMIT);
        assert!(patience.outlasts(Duration::from_secs(3600)));
        let steps = (1..)
            .find(|_| !patience.outlasts(RETURN_STEP_LIMIT))
            .unwrap();
        assert_eq!(steps, 99, "the long step counted as one");
    }
}
