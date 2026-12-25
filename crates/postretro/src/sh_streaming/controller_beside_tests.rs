//! A controller beside the running level: a mandatory wait raises no drain
//! budget, reaches no ceiling and is no visible miss until its promotion,
//! which starts its count from zero.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use postretro_test_log_capture::LogCapture;

use super::limit_tests::{hand_off, independent, ready_all, reply, view};
use super::waits::{SH_WAIT_BUDGET_TRIGGER_DRAINS, SH_WAIT_CEILING_DRAINS};

// Cluster 0 waits on the stream, mandatory, for twice the ceiling beside the
// running level: neither figure notices. After the promotion the drain past
// the trigger names the wait and the one past the ceiling logs it, each
// counted from the promotion.
#[test]
fn a_wait_beside_the_running_level_passes_no_limit_until_its_promotion() {
    let capture = LogCapture::start();
    let mut c = independent(2);
    c.stream_beside();
    view(&mut c, &[0], 0.0);
    ready_all(&mut c);
    for drain in 0..2 * SH_WAIT_CEILING_DRAINS {
        let (batch, _) = hand_off(&mut c);
        assert!(!batch.mandatory_wait_past_trigger, "drain {drain}");
        reply(&mut c, batch, &[0]);
    }
    assert_eq!(c.latest_update_miss_frames().waiting_on_stream, 0);

    c.promote();
    let mut named_after = None;
    for drain in 0..=SH_WAIT_CEILING_DRAINS {
        capture.assert_not_logged(log::Level::Warn, "drains on the write stream");
        let (batch, _) = hand_off(&mut c);
        if batch.mandatory_wait_past_trigger {
            named_after.get_or_insert(drain);
        }
        reply(&mut c, batch, &[0]);
    }
    assert_eq!(named_after, Some(SH_WAIT_BUDGET_TRIGGER_DRAINS + 1));
    capture.assert_logged_once(log::Level::Warn, "cluster 0 has waited");
    view(&mut c, &[0], 0.1);
    assert_eq!(c.latest_update_miss_frames().waiting_on_stream, 1);
}
