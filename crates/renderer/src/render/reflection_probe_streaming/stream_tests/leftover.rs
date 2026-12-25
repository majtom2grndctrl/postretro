//! A probe drain on what the running level's drain left of the frame's one
//! landing, and full-weight landing apart from lifted bounds.
//! See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds, Two loads)

use super::*;

fn left(lands: bool) -> DrainBounds<ProbeLeft> {
    DrainBounds::Left(ProbeLeft {
        time: std::time::Duration::ZERO,
        lands,
        installs: 0,
    })
}

impl Rig {
    fn land(&mut self, bounds: DrainBounds<ProbeLeft>) -> Vec<u32> {
        let report = self
            .drain_within(Settled, bounds, Vec::new())
            .expect("the stream runs");
        report.landed.iter().map(|landed| landed.probe).collect()
    }
}

// Probes of a load beside the running level land at full weight, one batch a
// frame for both loads: none after the running level's, and one at a time
// however many are ready. Only a lifted drain lands them all.
#[test]
fn a_settling_load_beside_lands_at_full_weight_within_the_frames_one_batch() {
    let Some(mut rig) = Rig::new(
        "a_settling_load_beside_lands_at_full_weight_within_the_frames_one_batch",
        section(8, 0, 64),
    ) else {
        return;
    };
    for probe in 0..4 {
        rig.water(play(0.0), &[], &[probe]);
        rig.thread.wait_idle();
    }
    // The play drains landed one each: 0, 1 and 2.
    assert!(
        rig.land(left(false)).is_empty(),
        "the running level landed one"
    );
    assert!(!rig.pools.landed_batch());
    assert_eq!(rig.land(left(true)), [3]);
    assert!(rig.pools.landed_batch());

    let park = rig.thread.park();
    for probe in 4..7 {
        rig.water(play(0.0), &[], &[probe]);
    }
    drop(park);
    rig.thread.wait_idle();
    assert_eq!(rig.land(left(true)), [4], "one, though three are ready");
    assert_eq!(rig.land(DrainBounds::Play), [5]);
    let map = rig.map(Water);
    assert!(
        map[3..6]
            .iter()
            .all(|entry| entry.slot != 0 && entry.installed == PROBE_INSTALL_SETTLED_TIME),
        "{map:?}"
    );
    rig.water(play(0.0), &[], &[7]);
    rig.thread.wait_idle();
    let lifted = rig.land(DrainBounds::Lifted);
    assert_eq!(lifted.last(), Some(&7), "every ready batch: {lifted:?}");
}
