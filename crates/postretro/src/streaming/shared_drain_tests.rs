//! One admission over two loads: whose items go first, the one budget they
//! share, and whose keys are whose.
//! See: context/lib/testing_guide.md

use super::super::drain_budget::{DrainClass, DrainRank, SETTLING_INSTALL_DECODED_BYTES_PER_DRAIN};
use super::*;

const MIB: u64 = 1024 * 1024;
use LoadRank::{Beside, Running};
use StreamResource::{LightmapBlock, ReflectionProbe, Sh};

fn sh(class: DrainClass, key: u32, bytes: u64) -> DrainItem {
    DrainItem {
        rank: DrainRank::sh(class, 0, key),
        bytes,
    }
}

fn block(class: DrainClass, lead: u32, key: u32, bytes: u64) -> DrainItem {
    DrainItem {
        rank: DrainRank::lightmap_block(class, 0, lead, key),
        bytes,
    }
}

fn probe(class: DrainClass, key: u32, bytes: u64) -> DrainItem {
    DrainItem {
        rank: DrainRank::reflection_probe(class, 0, 0, key),
        bytes,
    }
}

/// Offers `running` and `beside`, the beside load's first, and admits them
/// once within `budget`.
fn admitted(running: &[DrainItem], beside: &[DrainItem], budget: u64) -> SharedDrain {
    let mut drain = SharedDrain::default();
    drain.begin();
    for &item in beside {
        drain.offers(Beside).offer(item);
    }
    for &item in running {
        drain.offers(Running).offer(item);
    }
    drain.admit_within(budget).unwrap();
    drain
}

fn order(drain: &SharedDrain) -> Vec<(LoadRank, u32)> {
    let (items, _) = drain.ordered_items();
    items
        .iter()
        .map(|item| (item.load, item.item.rank.key()))
        .collect()
}

fn keys(drain: &SharedDrain, load: LoadRank, resource: StreamResource) -> Vec<u32> {
    drain.share(load).admitted_keys(resource).collect()
}

// The running load's last mandatory class goes ahead of the beside load's
// first, and no optional item of either goes ahead of a mandatory one.
#[test]
fn loads_admit_running_mandatory_then_beside_mandatory_then_optional_running_first() {
    let running = [
        sh(DrainClass::Hysteresis, 5, 1),
        sh(DrainClass::SeamWarm, 3, 1),
        probe(DrainClass::Lead, 2, 1),
        sh(DrainClass::Prefetch, 4, 1),
        block(DrainClass::Lead, 9, 1, 1),
        sh(DrainClass::Visible, 0, 1),
    ];
    let beside = [
        sh(DrainClass::SeamWarm, 13, 1),
        block(DrainClass::Lead, 0, 12, 1),
        sh(DrainClass::Pinned, 11, 1),
        sh(DrainClass::Visible, 10, 1),
    ];
    let drain = admitted(&running, &beside, MIB);
    assert_eq!(
        order(&drain),
        [
            (Running, 0),
            (Running, 1),
            (Running, 2),
            (Beside, 10),
            (Beside, 11),
            (Beside, 12),
            (Running, 3),
            (Running, 4),
            (Running, 5),
            (Beside, 13),
        ]
    );
}

#[test]
fn two_loads_spend_one_budget_between_them() {
    let running = [
        sh(DrainClass::Visible, 0, 3 * MIB),
        block(DrainClass::Lead, 0, 1, 2 * MIB),
    ];
    let beside = [
        sh(DrainClass::Visible, 2, 3 * MIB),
        block(DrainClass::Visible, 0, 3, 1),
    ];
    let drain = admitted(&running, &beside, 8 * MIB);
    assert_eq!(keys(&drain, Running, Sh), [0]);
    assert_eq!(keys(&drain, Running, LightmapBlock), [1]);
    assert_eq!(keys(&drain, Beside, Sh), [2]);
    assert_eq!(
        drain.share(Beside).admission(LightmapBlock),
        ResourceAdmission {
            admitted: 0,
            bytes: 0,
            left_behind: true,
        },
        "the running load's bytes left the beside load no room"
    );
}

// An oversized item always installs, but once a frame: the second load's
// first item is not the drain's first.
#[test]
fn one_oversized_item_is_admitted_each_frame_not_one_per_load() {
    let oversized = |key| sh(DrainClass::Visible, key, 9 * MIB);
    let both = admitted(&[oversized(0)], &[oversized(1)], 8 * MIB);
    assert_eq!(keys(&both, Running, Sh), [0]);
    assert!(keys(&both, Beside, Sh).is_empty());

    let beside_alone = admitted(&[], &[oversized(1)], 8 * MIB);
    assert_eq!(keys(&beside_alone, Beside, Sh), [1]);
}

// A key names a cluster, block or probe of one load's level.
#[test]
fn equal_keys_in_two_loads_are_admitted_and_read_back_apart() {
    for (resource, make) in [
        (
            Sh,
            (|bytes| sh(DrainClass::Visible, 7, bytes)) as fn(u64) -> DrainItem,
        ),
        (LightmapBlock, |bytes| {
            block(DrainClass::Visible, 0, 7, bytes)
        }),
        (ReflectionProbe, |bytes| {
            probe(DrainClass::Visible, 7, bytes)
        }),
    ] {
        let both = admitted(&[make(2)], &[make(3)], MIB);
        assert_eq!(both.share(Running).admission(resource).bytes, 2);
        assert_eq!(both.share(Beside).admission(resource).bytes, 3);

        let cut = admitted(&[make(2)], &[make(3)], 2);
        assert_eq!(keys(&cut, Running, resource), [7]);
        assert!(!cut.share(Running).admission(resource).left_behind);
        assert!(keys(&cut, Beside, resource).is_empty(), "{resource:?}");
        assert!(cut.share(Beside).admission(resource).left_behind);
    }
}

// A load on its own, at either rank, admits as one level always has: ordered
// by rank alone, the prefix that fits, the first whatever its size.
#[test]
fn one_load_admits_its_rank_ordered_prefix() {
    let classes = DrainClass::ALL;
    let items: Vec<DrainItem> = (0..60u32)
        .map(|index| {
            // A fixed scramble of class, resource and size.
            let mixed = index * 37 % 60;
            let class = classes[mixed as usize % classes.len()];
            let bytes = u64::from(mixed % 7 + 1) * MIB / 2;
            match mixed % 3 {
                0 => sh(class, index, bytes),
                1 => block(class, mixed * 11 % 5, index, bytes),
                _ => probe(class, index, bytes),
            }
        })
        .collect();
    let mut ranked = items.clone();
    ranked.sort_by_key(|item| item.rank);
    for budget in [
        1,
        MAX_INSTALL_DECODED_BYTES_PER_DRAIN,
        SETTLING_INSTALL_DECODED_BYTES_PER_DRAIN,
    ] {
        let mut total = 0;
        let fits = ranked
            .iter()
            .enumerate()
            .take_while(|(index, item)| {
                total += item.bytes;
                *index == 0 || total <= budget
            })
            .count();
        for (load, drain) in [
            (Running, admitted(&items, &[], budget)),
            (Beside, admitted(&[], &items, budget)),
        ] {
            let (ordered, admitted) = drain.ordered_items();
            let ordered: Vec<DrainItem> = ordered.iter().map(|item| item.item).collect();
            assert_eq!(ordered, ranked, "{load:?}");
            assert_eq!(admitted, fits, "{load:?} within {budget}");
        }
    }
}
