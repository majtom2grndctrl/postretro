// When each of the dev brute's attacks starts, against the ticks recorded from
// its contact forms before any of them became a strike.
// See: context/lib/entity_model.md §7c (Stances and attacks)

use postretro_foundation::{IrNode, IrValue};

use super::*;

/// One attack from the entry of its tell, at 60 Hz, on a target standing still
/// at the attack's contact reach.
struct Recorded {
    attack: &'static str,
    tell: &'static str,
    /// Metres on the ground plane, centre to centre: the attack's reach.
    reach: f32,
    /// Ticks from the tell's entry to the release's, then to each start.
    release: usize,
    starts: &'static [usize],
}

/// Read from the contact attacks at `ce52acfc`. A conversion keeps them.
const CONTACT_FORMS: [Recorded; 6] = [
    Recorded {
        attack: "jab",
        tell: "cock",
        reach: 2.0,
        release: 41,
        starts: &[48],
    },
    Recorded {
        attack: "slam",
        tell: "overhead",
        reach: 3.5,
        release: 56,
        starts: &[128],
    },
    Recorded {
        attack: "lunge",
        tell: "overhead",
        reach: 3.0,
        release: 56,
        starts: &[80],
    },
    Recorded {
        attack: "charge",
        tell: "bellow",
        reach: 2.5,
        release: 74,
        starts: &[74],
    },
    Recorded {
        attack: "combo",
        tell: "flurry",
        reach: 2.0,
        release: 121,
        starts: &[124, 143, 162],
    },
    Recorded {
        attack: "leap",
        tell: "crouch",
        reach: 3.5,
        release: 40,
        starts: &[112],
    },
];

/// The dev mod's manifest whose brute takes only `attack` from `tell`,
/// whatever its roll: the slam and the lunge share a tell.
fn only_attack(tell: &str, attack: &str) -> ModManifestResult {
    let mut manifest = dev_manifest();
    let brute = manifest
        .entities
        .iter_mut()
        .find(|entity| entity.canonical_name.as_deref() == Some("reference_enemy"))
        .expect("the dev mod ships the brute");
    let Some(BehaviorLayerDescriptor::Graph(offense)) = brute
        .behavior
        .as_mut()
        .map(std::sync::Arc::make_mut)
        .and_then(|behavior| behavior.envelope.activities.get_mut("engage"))
        .and_then(|engage| engage.layers.get_mut("offense"))
    else {
        panic!("the brute's offense is a graph");
    };
    let rows = offense.transitions.get_mut(tell).expect("the tell's rows");
    rows.retain(|row| row.queue.as_deref() == Some(attack));
    assert_eq!(rows.len(), 1, "one row leads from `{tell}` to `{attack}`");
    rows[0].when = IrNode::Const {
        value: IrValue::Bool(true),
    };
    manifest
}

/// Ticks from the tell's entry to the release's and to each start of `attack`
/// before the release is left for another.
fn start_ticks(row: &Recorded) -> (usize, Vec<usize>) {
    let mut stepped = false;
    let run = brute_run_in(
        only_attack(row.tell, row.attack),
        None,
        row.tell,
        row.attack,
        Vec3::new(1.5, 0.0, 0.0),
        8.0,
        |shipped, brute, paths| {
            let in_tell = paths
                .last()
                .is_some_and(|path| path.ends_with(&format!("/{}", row.tell)));
            (in_tell && !std::mem::replace(&mut stepped, true)).then(|| {
                let from = shipped
                    .reg
                    .get_component::<Transform>(shipped.player)
                    .unwrap()
                    .position;
                shipped.away_from(brute, from, row.reach)
            })
        },
    );
    let tell = run.entered(row.tell);
    let leaf = format!("{}_release", row.attack);
    let release = run.entered(&leaf);
    let end = entry_tick(&run.paths, &leaf, release + 1).unwrap_or(run.paths.len());
    let starts = run
        .fired
        .iter()
        .filter(|tick| (release..end).contains(*tick))
        .map(|tick| tick - tell)
        .collect();
    (release - tell, starts)
}

#[test]
fn shipped_brute_attacks_start_on_the_ticks_their_contact_forms_did() {
    for row in &CONTACT_FORMS {
        assert_eq!(
            start_ticks(row),
            (row.release, row.starts.to_vec()),
            "{} from {}",
            row.attack,
            row.tell
        );
    }
}
