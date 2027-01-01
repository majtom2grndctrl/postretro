// Opt-in paired measurement through the real scheduler and fixed-tick AI callback.
// See: context/lib/testing_guide.md §3 (Resource bounds)
use super::*;
use std::time::Instant;

const ENEMIES: usize = 256;
const HALF: usize = ENEMIES / 2;
const TICKS: u32 = 1200;
// The two-weapon cohort gets one wield request every two seconds, alternating
// pistol and rifle.
const REQUEST_INTERVAL: u32 = 120;
const REQUESTS: usize = (TICKS / REQUEST_INTERVAL) as usize;
const WARMUPS: usize = 2;
const RUNS: usize = 7;

struct Sample {
    ns_per_tick: f64,
    switches: usize,
    warning_skips: usize,
    two_record_bytes: f64,
    one_record_bytes: f64,
    snapshot_bytes: usize,
    join_frames: usize,
    join_bytes: usize,
}

fn sample(equipment: bool) -> Sample {
    let capture = postretro_test_log_capture::LogCapture::start();
    let mut s = FullSession::new();
    for descriptor in &mut s.net.descriptors {
        if descriptor.behavior.is_none() {
            continue;
        }
        std::sync::Arc::make_mut(descriptor.behavior.as_mut().unwrap())
            .ai
            .always_active = true;
        descriptor.equipment = equipment.then(|| {
            let weapons = if descriptor.canonical_name.as_deref() == Some("grunt") {
                vec!["rifle", "pistol"]
            } else {
                vec!["rifle"]
            };
            serde_json::from_value(serde_json::json!([
                {"set":{"name":"kit","weapons":weapons,"gear":["visor"]}}
            ]))
            .unwrap()
        });
    }
    let mut cohorts = [Vec::new(), Vec::new()];
    for (cohort, class) in ["grunt", "trooper"].into_iter().enumerate() {
        for _ in 0..HALF {
            let id = s.net.spawn(class);
            let mut brain = s
                .net
                .host
                .get_component::<BrainComponent>(id)
                .unwrap()
                .clone();
            brain.always_active = AlwaysActive::On;
            s.net.host.set_component(id, brain).unwrap();
            cohorts[cohort].push(id);
        }
    }
    assert_eq!(
        s.net.host.iter_with_kind(ComponentKind::Brain).count(),
        ENEMIES
    );
    // Both sides share one graph, naming only the rifle, and authored identities.
    // Only equipment blocks differ; neither side has a graph wield action. The AI
    // work is not identical: while an equipped grunt's rifle is not ready in hand,
    // its rifle attack is unavailable and it waits in `idle` rather than `shoot`,
    // so the measured delta mixes switching cost with that activity change.
    // The real 16KiB join admission budget may split the 256 keyframes.
    // ACK each actual carrier; gather first/full records without overriding it.
    let mut raw = s.packet();
    let mut records = BTreeMap::new();
    let mut join_frames = 0;
    let mut join_bytes = 0;
    for frame in 0..8 {
        join_frames += 1;
        join_bytes += wire::encode(&raw).len();
        for record in &raw.records {
            records
                .entry(record.network_id)
                .or_insert_with(|| record.clone());
        }
        s.net.receive(&raw);
        if records.len() == ENEMIES {
            break;
        }
        raw = s.net.packet(frame + 1);
    }
    assert_eq!(records.len(), ENEMIES);
    // Logical full-state encoding is separate from the actual admitted train.
    raw.records = records.into_values().collect();
    let bytes = cohorts.each_ref().map(|ids| {
        let total: usize = ids
            .iter()
            .map(|&id| {
                let nid = s.net.allocator.stamp(id).0;
                let record = raw
                    .records
                    .iter()
                    .find(|record| record.network_id == nid)
                    .unwrap();
                assert_eq!(record.has_npc_equipment, equipment);
                wire::encode(record).len()
            })
            .sum();
        total as f64 / HALF as f64
    });
    let snapshot_bytes = wire::encode(&raw).len();
    s.ai_tick_ns = Some(Vec::with_capacity(TICKS as usize));
    let mut switches = 0;
    for tick in 0..TICKS {
        let request = tick % REQUEST_INTERVAL == 0;
        if request {
            let weapon = if (tick / REQUEST_INTERVAL).is_multiple_of(2) {
                "pistol"
            } else {
                "rifle"
            };
            s.net.host.queue_npc_equipment_request(NpcEquipmentRequest {
                subjects: cohorts[0].clone(),
                kind: NpcEquipmentRequestKind::Wield {
                    weapon: weapon.into(),
                },
            });
        }
        // Queue/apply, warnings, mounts and schedule construction are outside
        // the timed AI span; every machine/resource tick remains in it.
        s.step(false, false, None);
        if request {
            switches += cohorts[0]
                .iter()
                .filter(|&&id| s.net.host.npc_equipment(id).unwrap().switching())
                .count();
        }
        assert!(
            s.shots.is_empty(),
            "a friendly target keeps both sides from firing"
        );
    }
    let nanos = s.ai_tick_ns.take().unwrap();
    assert_eq!(nanos.len(), TICKS as usize);
    // Couples to the skip warning's prose; acceptable in this non-gating measurement.
    let warning_skips = capture
        .records()
        .iter()
        .filter(|record| {
            record.level == log::Level::Warn
                && record.message.contains("does not carry weapon `pistol`")
        })
        .count();
    // Equipped, every request switches. Baseline grunts carry only the rifle:
    // each pistol request warns and skips, each rifle request is a no-op.
    let (expected_switches, expected_skips) = if equipment {
        (HALF * REQUESTS, 0)
    } else {
        (0, HALF * REQUESTS / 2)
    };
    assert_eq!(switches, expected_switches);
    assert_eq!(warning_skips, expected_skips);
    Sample {
        ns_per_tick: nanos.iter().sum::<u128>() as f64 / f64::from(TICKS),
        switches,
        warning_skips,
        two_record_bytes: bytes[0],
        one_record_bytes: bytes[1],
        snapshot_bytes,
        join_frames,
        join_bytes,
    }
}

#[test]
#[ignore = "manual E10 paired 256-NPC capacity measurement; needs RAYON_NUM_THREADS=1; run alone with --test-threads=1 --nocapture"]
fn npc_equipment_capacity_256_enemies_reports_paired_ai_cost_and_snapshot_bytes() {
    assert_eq!(
        std::env::var("RAYON_NUM_THREADS").as_deref(),
        Ok("1"),
        "pins one worker for a comparable AI cost; set RAYON_NUM_THREADS=1"
    );
    let start = Instant::now();
    let mut baseline = Vec::new();
    let mut equipped = Vec::new();
    for run in 0..WARMUPS + RUNS {
        // Alternate the paired order to reduce systematic thermal/order bias.
        let (base, equip) = if run % 2 == 0 {
            (sample(false), sample(true))
        } else {
            let equip = sample(true);
            (sample(false), equip)
        };
        if run >= WARMUPS {
            baseline.push(base);
            equipped.push(equip);
        }
    }
    for (label, samples) in [("baseline", &mut baseline), ("equipment", &mut equipped)] {
        samples.sort_by(|a, b| a.ns_per_tick.total_cmp(&b.ns_per_tick));
        let mid = &samples[RUNS / 2];
        // Capture assigns network IDs from the production HashSet walk.
        // Report wire-size spread instead of assuming identical packed IDs.
        assert!(
            samples
                .iter()
                .all(|s| s.switches == mid.switches && s.warning_skips == mid.warning_skips)
        );
        for sample in samples.iter() {
            println!(
                "E10_CAP_SIZE {label}: two={:.2}, one={:.2}, logical_full={}, join_frames={}, join_bytes={}",
                sample.two_record_bytes,
                sample.one_record_bytes,
                sample.snapshot_bytes,
                sample.join_frames,
                sample.join_bytes
            );
        }
        println!(
            "E10_CAP {label}: NPCs={ENEMIES}, warmups={WARMUPS}, runs={RUNS}, ticks={TICKS}, median_ai_ns_per_tick={:.0}, accepted_switches_per_run={}, warning_skips_per_run={}, two_cohort_record_bytes={:.1}, one_cohort_record_bytes={:.1}, logical_full_snapshot_bytes={}, join_frames={}, actual_join_train_bytes={}",
            mid.ns_per_tick,
            mid.switches,
            mid.warning_skips,
            mid.two_record_bytes,
            mid.one_record_bytes,
            mid.snapshot_bytes,
            mid.join_frames,
            mid.join_bytes
        );
    }
    println!(
        "E10_CAP elapsed_seconds={:.2}",
        start.elapsed().as_secs_f64()
    );
}
