// A capture run's script clock.
// See: context/lib/testing_guide.md

use super::*;

#[test]
fn script_clock_reads_whole_seconds_at_whole_second_ticks() {
    for seconds in [0u32, 1, 90, 3600] {
        let read = script_time_after(seconds * 60);
        assert!((read - f64::from(seconds)).abs() < 1.0e-12, "{read}");
    }
}
