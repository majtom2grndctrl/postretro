// What a layer's blinks take of its budget.
// See: context/plans/in-progress/living-sky/index.md (Limits)

use super::*;

#[test]
fn a_blink_counts_the_switches_a_second_can_hold() {
    for (seconds, share, edges) in [
        (0.2, 0.5, 4),
        (0.5, 0.8, 4),
        (0.9, 0.5, 4),
        (1.0, 0.5, 2),
        (2.0, 0.5, 2),
        (2.5, 0.5, 1),
        (3.0, 0.8, 2),
        (280.0, 0.8, 1),
        // On again within a second, however long the loop.
        (40.0, 0.99, 2),
    ] {
        let blink = SkyHelper {
            rule: SkyHelperRule::Blink { seconds, share },
            span: None,
            facing: 0.0,
            orders: Vec::new(),
        };
        assert_eq!(blink_edges(&blink), edges, "{seconds} s, {share}");
    }
}
