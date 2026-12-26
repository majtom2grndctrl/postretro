// A weapon switch cut by an entry into a staggered activity: the switch goes on
// without its clip, on the lower's own timer, and ends with the next weapon up.
// See: context/lib/entity_model.md §7c

use super::*;

const BROKEN: &str = "broken";

#[test]
fn entering_a_staggered_activity_mid_switch_finishes_it_on_the_timer() {
    // 100 ms down is 6 ticks and 50 ms up is 3, counting the tick that starts
    // each. The clip's own swap, at 0.8 s, never comes.
    const LOWERED: usize = 5;
    const RAISED: usize = 8;
    for broken_at in [2, LOWERED + 1] {
        let mut graph = switch_graph(Some("drawn"), true);
        let down = BehaviorActivityDescriptor {
            staggered: true,
            ..act("hit_reaction", None)
        };
        graph.envelope.activities.insert("down".into(), down);
        let broken = IrNode::Ge {
            a: Box::new(brain_input(&format!("@state.{BROKEN}"))),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(1.0),
            }),
        };
        graph
            .envelope
            .transitions
            .insert("*".into(), vec![edge("down", broken)]);
        // A clip that times the swap by the timer's own tick, for the later cut.
        let swap = if broken_at < LOWERED { 0.8 } else { 0.083 };
        let (mut scene, enemy) = switch_scene(&graph, &[("drawn", swap)], 100, 50, false);
        for tick in 0..60 {
            if tick == broken_at {
                let state = scene.reg.entity_state_mut(enemy).unwrap();
                state.set(BROKEN, 1.0);
            }
            scene.tick();
            let label = format!("broken at {broken_at}, tick {tick}");
            assert_eq!(scene.state(enemy) == "down", tick >= broken_at, "{label}");
            let expected = if tick < LOWERED { FIRST } else { NEXT };
            assert_eq!(hand(&scene, enemy), expected, "{label}");
            assert_eq!(phase(&scene, enemy).is_none(), tick >= RAISED, "{label}");
        }
    }
}
