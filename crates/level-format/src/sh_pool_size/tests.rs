use super::*;
use crate::cluster_directory::{ClusterResourceDomain, ShMandatoryBoundFamily};
use crate::delta_sh_volumes::delta_probe_f16_stride;

const INDIRECT: u32 = 27;
const ANIMATED_DIRECT: u32 = 45;

/// A level with a dense slot of every shipped atlas and two sparse families.
fn map() -> ShPoolMap {
    let family = |section_id, whole| ShSparseFamily {
        section_id,
        cell_count: 2_000,
        whole,
        descriptor_indices: Some(8),
    };
    ShPoolMap {
        dense_slots: 100_000,
        slot_bytes: 2_176,
        families: vec![
            family(INDIRECT, (40_000, 4_000_000)),
            family(ANIMATED_DIRECT, (5_000, 500_000)),
        ],
    }
}

fn bound(dense_slots: u32, indirect: (u32, u32), animated: (u32, u32)) -> ShPoolBound {
    ShPoolBound {
        dense_slots,
        sparse: BTreeMap::from([(INDIRECT, indirect), (ANIMATED_DIRECT, animated)]),
    }
}

fn first(bound: &ShPoolBound) -> ShPoolPlan {
    plan_sh_pool(&map(), bound, ShPoolLayers::First, &ShPoolLimits::ENGINE).unwrap()
}

/// `(capacity, bytes)`.
type Family = ((u32, u32), u64);

struct Expected {
    bound: ShPoolBound,
    dense_slots: u32,
    shape: AtlasShape,
    indirect: Family,
    animated: Family,
    dense_bytes: u64,
    bytes: u64,
}

fn shape(tiles_per_row: u32, tiles_per_layer: u32, layers: u32) -> AtlasShape {
    AtlasShape {
        tiles_per_row,
        tiles_per_layer,
        layers,
        slots: tiles_per_layer * layers,
    }
}

/// The families of a pool that holds the map.
const WHOLE: (Family, Family) = (
    ((40_001, 4_000_002), 8_320_012),
    ((5_001, 500_002), 1_040_012),
);

fn whole_pool(bound: ShPoolBound, dense_slots: u32) -> Expected {
    Expected {
        bound,
        dense_slots,
        shape: shape(112, 12_544, 8),
        indirect: WHOLE.0,
        animated: WHOLE.1,
        dense_bytes: 218_365_952,
        bytes: 227_725_976,
    }
}

// The figures the renderer allocated before sizing had one source, from an
// empty bound to one past the whole map. A change here changes how much VRAM a
// level takes.
#[test]
fn a_bound_takes_the_slots_layers_and_bytes_it_always_took() {
    let sentinel = ((1, 2), 12);
    let table = [
        Expected {
            bound: bound(0, (0, 0), (0, 0)),
            dense_slots: 1,
            shape: shape(30, 900, 1),
            indirect: sentinel,
            animated: sentinel,
            dense_bytes: 1_958_400,
            bytes: 1_958_424,
        },
        Expected {
            bound: bound(4, (1, 37), (0, 0)),
            dense_slots: 5,
            shape: shape(30, 900, 1),
            indirect: ((3, 50), 124),
            animated: sentinel,
            dense_bytes: 1_958_400,
            bytes: 1_958_536,
        },
        Expected {
            bound: bound(1_000, (400, 43_201), (50, 5_400)),
            dense_slots: 1_250,
            shape: shape(30, 900, 2),
            indirect: ((501, 54_004), 112_016),
            animated: ((64, 6_752), 14_016),
            dense_bytes: 3_916_800,
            bytes: 4_042_832,
        },
        Expected {
            bound: bound(40_000, (16_000, 1_600_000), (2_000, 200_000)),
            dense_slots: 50_000,
            shape: shape(80, 6_320, 8),
            indirect: ((20_001, 2_000_002), 4_160_012),
            animated: ((2_501, 250_002), 520_012),
            dense_bytes: 110_018_560,
            bytes: 114_698_584,
        },
        Expected {
            bound: bound(77_759, (30_000, 3_000_000), (4_000, 400_000)),
            dense_slots: 97_199,
            shape: shape(111, 12_210, 8),
            indirect: ((37_501, 3_750_002), 7_800_012),
            animated: WHOLE.1,
            dense_bytes: 212_551_680,
            bytes: 221_391_704,
        },
        // One slot short of the map, but the last layer's padding holds it.
        whole_pool(bound(79_999, (31_000, 3_100_000), (4_000, 400_000)), 99_999),
        whole_pool(
            bound(80_000, (31_000, 3_100_000), (4_000, 400_000)),
            100_000,
        ),
        whole_pool(
            bound(100_000, (40_000, 4_000_000), (5_000, 500_000)),
            100_000,
        ),
        whole_pool(
            bound(150_000, (60_000, 6_000_000), (7_000, 700_000)),
            100_000,
        ),
    ];
    for expected in table {
        let plan = first(&expected.bound);
        let at = expected.bound.dense_slots;
        let family = |id| {
            let family = &plan.sparse[&id];
            (family.capacity, family.bytes())
        };
        assert_eq!(plan.dense_slots, expected.dense_slots, "bound {at}");
        assert_eq!(plan.shape, expected.shape, "bound {at}");
        assert_eq!(family(INDIRECT), expected.indirect, "bound {at}");
        assert_eq!(family(ANIMATED_DIRECT), expected.animated, "bound {at}");
        assert_eq!(plan.dense_bytes, expected.dense_bytes, "bound {at}");
        assert_eq!(plan.bytes(), Ok(expected.bytes), "bound {at}");
    }
}

// The hallway, where the headroom stands, campaign-test, where the whole map
// caps it, a map that is all bound, and a small bound on a large map.
#[test]
fn shipped_maps_take_the_dense_shapes_they_always_took() {
    for (worst, whole, slots, expected) in [
        (168_017, 731_008, 210_022, shape(163, 26_406, 8)),
        (39_634, 41_726, 41_726, shape(73, 5_256, 8)),
        (18_327, 18_327, 18_327, shape(48, 2_304, 8)),
        (4, 1_000_000, 5, shape(94, 8_836, 1)),
    ] {
        let map = ShPoolMap {
            dense_slots: whole,
            slot_bytes: 576,
            families: Vec::new(),
        };
        let bound = ShPoolBound {
            dense_slots: worst,
            sparse: BTreeMap::new(),
        };
        let plan = plan_sh_pool(&map, &bound, ShPoolLayers::First, &ShPoolLimits::ENGINE).unwrap();
        assert_eq!((plan.dense_slots, plan.shape), (slots, expected));
    }
}

// A resize cannot change a slot's place in its layer, so a shrink drops whole
// layers of the session's size and can cost more than a first pool would.
#[test]
fn a_resize_keeps_the_sessions_layer_size() {
    let session = first(&bound(40_000, (16_000, 1_600_000), (2_000, 200_000))).shape;
    let window = bound(1_000, (400, 43_201), (50, 5_400));
    let shrunk = plan_sh_pool(
        &map(),
        &window,
        ShPoolLayers::Session(session),
        &ShPoolLimits::ENGINE,
    )
    .unwrap();
    let fresh = first(&window);
    assert_eq!(shrunk.dense_slots, fresh.dense_slots);
    assert_eq!(shrunk.sparse, fresh.sparse, "sparse pools have no layers");
    assert_eq!(shrunk.shape, shape(80, 6_320, 1));
    assert_eq!(shrunk.dense_bytes, 13_752_320);
    assert_eq!(shrunk.bytes(), Ok(13_878_352));
}

// An odd stride makes a row's reservation exceed its payload. A cap of the
// plain sum would refuse the last rows of a wholly mandatory map.
#[test]
fn a_familys_whole_counts_each_rows_word_reservation() {
    let rows = ShSparseRows {
        section_id: INDIRECT,
        affinity_dims: [2, 1, 1],
        tile_dimension: 5,
        valid_probe_masks: &[1, 1],
        cell_levels: &[0, 0],
        affinity_offsets: &[0, 1, 2],
        affinity_light_count: 2,
        descriptor_indices: None,
    };
    let stride = delta_probe_f16_stride(5) as u32;
    assert_eq!(stride % 2, 1);
    let family = rows.family().unwrap();
    assert_eq!(family.whole, (2, 2 * (stride + 1)));
    assert_eq!(family.cell_count, 2);
}

#[test]
fn an_entry_reads_as_a_bound_keyed_by_section() {
    let resources = [34, INDIRECT].map(|section_id| ClusterResourceRecord {
        section_id,
        domain: ClusterResourceDomain::AffinityCell,
        dimensions: [1, 1, 1],
    });
    let entry = |resource_index| ShMandatoryBoundEntry {
        lead: 0,
        worst_dense_slots: 7,
        worst_cell: 0,
        families: vec![ShMandatoryBoundFamily {
            resource_index,
            worst_entries: 3,
            worst_tile_f16: 5,
        }],
    };
    assert_eq!(
        ShPoolBound::from_entry(&entry(1), &resources),
        Some(ShPoolBound {
            dense_slots: 7,
            sparse: BTreeMap::from([(INDIRECT, (3, 5))]),
        })
    );
    assert_eq!(ShPoolBound::from_entry(&entry(2), &resources), None);
}
