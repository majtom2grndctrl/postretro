// A client's stream that stalls under its quick swing.

use super::*;

// Regression: P15. As for a swing of the weapon in hand, the host took the one it had
// finished for one that was cut.
#[test]
fn conditioned_quick_swing_the_host_finishes_in_a_stall_keeps_its_whole_window() {
    for link in links() {
        for stall in [10, 60] {
            let mut joined = Joined::holding(link, rifle());
            joined.step(STAB);
            joined.fixture.stall_uplink();
            joined.play(1 + stall, |_| OPEN);
            joined.fixture.end_stall();
            joined.assert_both_ran(&[(0, QUICK)]);
            near(joined.fixture.damage(), KNIFE_DAMAGE);
            assert!(!joined.fixture.cancelled(quick(0)), "{stall}, {link:?}");
        }
    }
}
