// Mover probe channel table: layout, term resolution, cell writes and row
// membership, GPU-free. Compose proofs are in `compose_tests.rs`.
// See: context/lib/rendering_pipeline.md §4 (Mover state lighting)

use postretro_level_format::mover_probe_channel::{
    MOVER_IRRADIANCE_TILE_F16_COUNT, MoverChannelCell, MoverDirectRecord, MoverLightNamespace,
    MoverPayloadPlacement, MoverProbeChannelSection, MoverRecord,
};

use super::layout::{
    GatedLightRows, MoverChannelInputs, MoverChannelLayout, MoverChannelRows, NO_LIGHT, NO_STATE,
    TermFamily, WholeTermRows,
};

const TILE: usize = MOVER_IRRADIANCE_TILE_F16_COUNT;

/// One term record of a fixture section: its light, its own tile's fill
/// (`None` borrows from a delta family), its probes, and per mover `(id,
/// q₀, q₁)` at every masked probe.
pub(super) struct FixtureRecord {
    pub(super) cell: u32,
    pub(super) namespace: MoverLightNamespace,
    pub(super) light: u32,
    pub(super) own_tile: Option<u16>,
    pub(super) mask: u64,
    pub(super) movers: Vec<(u32, u8, u8)>,
}

/// A resident direct-only section over `dims` affinity cells, every probe
/// valid. Records must ascend by (cell, namespace, light).
pub(super) fn fixture_section(
    dims: [u32; 3],
    records: &[FixtureRecord],
) -> MoverProbeChannelSection {
    let mut cells: Vec<u32> = records.iter().map(|record| record.cell).collect();
    cells.dedup();
    let mut section = MoverProbeChannelSection {
        affinity_factor: 4,
        affinity_dims: dims,
        direct_placement: MoverPayloadPlacement::Resident,
        bounce_placement: MoverPayloadPlacement::Resident,
        cells: cells
            .iter()
            .map(|&cell| MoverChannelCell {
                cell,
                valid_probe_mask: u64::MAX,
            })
            .collect(),
        direct_offsets: vec![0],
        direct_records: Vec::new(),
        mover_offsets: vec![0],
        direct_movers: Vec::new(),
        visibility: Vec::new(),
        own_tiles: Vec::new(),
        bounce_offsets: vec![0; cells.len() + 1],
        bounce_entries: Vec::new(),
        bounce_tiles: Vec::new(),
        depth_records: Vec::new(),
        depth_tiles: Vec::new(),
        mover_records: Vec::new(),
    };
    for &cell in &cells {
        for record in records.iter().filter(|record| record.cell == cell) {
            section.direct_records.push(MoverDirectRecord {
                namespace: record.namespace,
                carries_own_tile: record.own_tile.is_some(),
                light_index: record.light,
                probe_mask: record.mask,
            });
            let probes = record.mask.count_ones() as usize;
            for &(mover, q0, q1) in &record.movers {
                section.direct_movers.push(mover);
                for _ in 0..probes {
                    section.visibility.extend_from_slice(&[q0, q1]);
                }
            }
            section
                .mover_offsets
                .push(section.direct_movers.len() as u32);
            if let Some(fill) = record.own_tile {
                section
                    .own_tiles
                    .extend(std::iter::repeat_n(fill, probes * TILE));
            }
        }
        section
            .direct_offsets
            .push(section.direct_records.len() as u32);
    }
    let mut movers = section.mover_ids();
    movers.dedup();
    section.mover_records = movers
        .into_iter()
        .map(|mover_id| MoverRecord::termini(mover_id, 0.0, 1.0))
        .collect();
    section
}

pub(super) fn record(
    cell: u32,
    namespace: MoverLightNamespace,
    light: u32,
    own_tile: Option<u16>,
    mask: u64,
    movers: Vec<(u32, u8, u8)>,
) -> FixtureRecord {
    FixtureRecord {
        cell,
        namespace,
        light,
        own_tile,
        mask,
        movers,
    }
}

/// Id 41 over `cells` cells, every probe valid at L0, selection slot 0 at
/// each, its tiles all `fill`.
struct StaticFamily {
    masks: Vec<u64>,
    levels: Vec<u8>,
    offsets: Vec<u32>,
    lights: Vec<u32>,
    tiles: Vec<u16>,
}

impl StaticFamily {
    fn new(cells: usize, fill: u16) -> Self {
        Self {
            masks: vec![u64::MAX; cells],
            levels: vec![0; cells],
            offsets: (0..=cells as u32).collect(),
            lights: vec![0; cells],
            tiles: vec![fill; cells * 64 * TILE],
        }
    }

    fn family(&self) -> TermFamily<'_> {
        TermFamily {
            name: "id 41",
            valid_probe_masks: &self.masks,
            cell_levels: &self.levels,
            affinity_offsets: &self.offsets,
            affinity_lights: &self.lights,
        }
    }
}

fn inputs<'a>(
    section: &'a MoverProbeChannelSection,
    static_terms: Option<TermFamily<'a>>,
) -> MoverChannelInputs<'a> {
    MoverChannelInputs {
        section: Some(section),
        entity_shadow_lights: &[5],
        static_terms,
        animated_terms: None,
        animation_descriptor_indices: &[],
        indirect_descriptor_indices: &[],
    }
}

const F16_QUARTER: u16 = 0x3400;
const F16_EIGHTH: u16 = 0x3000;

#[test]
fn records_lay_out_static_lights_first_with_their_light_keys_and_mover_slots() {
    let family = StaticFamily::new(1, F16_QUARTER);
    // Wire order: AlphaLights 5 (selected), bake-only 0.
    let section = fixture_section(
        [1, 1, 1],
        &[
            record(
                0,
                MoverLightNamespace::StaticLight,
                5,
                None,
                0b11,
                vec![(7, 0, 255)],
            ),
            record(
                0,
                MoverLightNamespace::BakeOnlyStaticLight,
                0,
                Some(F16_EIGHTH),
                0b100,
                vec![(3, 10, 20), (7, 255, 0)],
            ),
        ],
    );
    let layout = MoverChannelLayout::build(&inputs(&section, Some(family.family())), false)
        .expect("the fixture lays out");
    let words = layout.initial_words();
    assert_eq!(words[0], 1, "one listed cell");
    assert_eq!(words[words[1] as usize], 0, "affinity cell 0");
    let ranges = words[2] as usize;
    assert_eq!(&words[ranges..ranges + 3], &[0, 2, 2], "two static records");
    let records = words[3] as usize;
    assert_eq!(
        words[records + 2],
        0,
        "AlphaLights 5 promotes from selection slot 0"
    );
    assert_eq!(
        words[records + 8 + 2],
        NO_LIGHT,
        "a bake-only light never promotes"
    );
    assert_eq!(layout.mover_ids(), &[3, 7]);
    let t = layout.t_byte_offset() as usize / 4;
    assert_eq!(
        &words[t..t + 4],
        &[NO_STATE.to_bits(), 0, NO_STATE.to_bits(), 0],
        "no state, bracket 0, until handed over"
    );
    // Mover 7 (slot 1) gates both static records in cell 0; mover 3 (slot 0)
    // one. Pass B rows hold none: no animated light is gated.
    assert_eq!(layout.rows().static_by_mover.rows(1), &[0]);
    assert_eq!(layout.rows().static_by_mover.rows(0), &[0]);
    assert!(layout.rows().animated_by_mover.rows(1).is_empty());
    let gated = layout.gated_light_rows();
    assert_eq!(
        gated.static_direct,
        [(0, 0)],
        "the bake-only light has none"
    );
    assert!(gated.animated_direct.is_empty());
    assert!(!layout.rows().has_animated(0));
}

/// Data half: a record carrying its own tile and one borrowing
/// id 41's per-probe term write the same T when the tiles agree.
#[test]
fn an_own_tile_and_a_borrowed_id_41_tile_write_the_same_term() {
    let family = StaticFamily::new(1, F16_QUARTER);
    let borrowed = fixture_section(
        [1, 1, 1],
        &[record(
            0,
            MoverLightNamespace::StaticLight,
            5,
            None,
            0b1,
            vec![(7, 0, 255)],
        )],
    );
    let own = fixture_section(
        [1, 1, 1],
        &[record(
            0,
            MoverLightNamespace::StaticLight,
            5,
            Some(F16_QUARTER),
            0b1,
            vec![(7, 0, 255)],
        )],
    );
    let rows = WholeTermRows::new(family.family(), &family.tiles);
    let write = |section: &MoverProbeChannelSection| {
        let layout =
            MoverChannelLayout::build(&inputs(section, Some(family.family())), false).unwrap();
        let slices = section.cell_slices();
        layout
            .held_writes(section, &slices, |cell, _| rows.row(cell))
            .unwrap()
    };
    let (borrowed, own) = (write(&borrowed), write(&own));
    assert_eq!(borrowed.len(), 1);
    // The cell's payload: its tiles, then its q bytes padded to a word.
    let pair = u32::from(F16_QUARTER) | (u32::from(F16_QUARTER) << 16);
    let mut expected = vec![pair; TILE / 2];
    expected.push(u32::from_le_bytes([0, 255, 0, 0]));
    assert_eq!(borrowed[0].words, expected);
    assert_eq!(borrowed[0].words, own[0].words);
}

/// An unflagged record whose family is absent at load
/// composes ungated; one whose family holds no L0 entry is refused.
#[test]
fn a_missing_family_leaves_the_record_ungated_and_a_coarse_cell_is_refused() {
    let section = fixture_section(
        [1, 1, 1],
        &[record(
            0,
            MoverLightNamespace::StaticLight,
            5,
            None,
            0b1,
            vec![(7, 0, 255)],
        )],
    );
    let layout = MoverChannelLayout::build(&inputs(&section, None), false).unwrap();
    assert_eq!(layout.record_count(), 0);
    assert_eq!(layout.ungated_records(), 1);

    let mut coarse = StaticFamily::new(1, F16_QUARTER);
    coarse.levels[0] = 1;
    let error =
        MoverChannelLayout::build(&inputs(&section, Some(coarse.family())), false).unwrap_err();
    assert!(error.to_string().contains("not L0"), "{error}");

    let mut other_light = StaticFamily::new(1, F16_QUARTER);
    other_light.lights[0] = 3;
    let error = MoverChannelLayout::build(&inputs(&section, Some(other_light.family())), false)
        .unwrap_err();
    assert!(error.to_string().contains("holds no entry"), "{error}");
}

/// A streamed load whose id-40 selection the loader cleared still lists
/// id 41's metadata; it composes like the whole load, which drops id 41: a
/// record borrowing from id 41 is ungated and counted, never refused, and a
/// record carrying its own tile still gates.
#[test]
fn a_cleared_selection_composes_like_the_whole_load() {
    let section = fixture_section(
        [1, 1, 1],
        &[
            record(
                0,
                MoverLightNamespace::StaticLight,
                5,
                None,
                0b1,
                vec![(7, 0, 255)],
            ),
            record(
                0,
                MoverLightNamespace::BakeOnlyStaticLight,
                0,
                Some(F16_QUARTER),
                0b10,
                vec![(7, 0, 255)],
            ),
        ],
    );
    let family = StaticFamily::new(1, F16_QUARTER);
    let whole_inputs = MoverChannelInputs {
        entity_shadow_lights: &[],
        ..inputs(&section, None)
    };
    let streamed_inputs = MoverChannelInputs {
        entity_shadow_lights: &[],
        ..inputs(&section, Some(family.family()))
    };
    let whole = MoverChannelLayout::build(&whole_inputs, false).unwrap();
    let streamed = MoverChannelLayout::build(&streamed_inputs, false)
        .expect("a cleared selection disables id 41; it is not refused");
    assert_eq!(streamed.ungated_records(), 1);
    assert_eq!(streamed.record_count(), 1, "the own-tile record gates");
    assert_eq!(streamed.ungated_records(), whole.ungated_records());
    assert_eq!(streamed.initial_words(), whole.initial_words());
    assert_eq!(streamed.rows(), whole.rows());
    let slices = section.cell_slices();
    assert_eq!(
        streamed
            .held_writes(&section, &slices, |_, _| None)
            .unwrap(),
        whole.held_writes(&section, &slices, |_, _| None).unwrap()
    );
}

/// A streamed payload's masks are unchecked at load under async: the cell
/// check before any write covers them, and a mask that is not tight is
/// refused.
#[test]
fn a_cell_whose_mask_is_not_tight_is_refused_at_write() {
    let mut section = fixture_section(
        [1, 1, 1],
        &[record(
            0,
            MoverLightNamespace::BakeOnlyStaticLight,
            0,
            Some(F16_QUARTER),
            0b11,
            vec![(7, 0, 255)],
        )],
    );
    // The second masked probe now stores 255 at both termini.
    section.visibility[2] = 255;
    section.visibility[3] = 255;
    let layout = MoverChannelLayout::build(&inputs(&section, None), false).unwrap();
    let error = layout
        .held_writes(&section, &section.cell_slices(), |_, _| None)
        .unwrap_err();
    assert!(error.to_string().contains("not tight"), "{error}");
}

/// A three-pose bake-only light at local probes 0 and 33 of cell 0, gated
/// by mover 7 with q `q` (probe-major, three poses a probe).
fn three_pose_section(q: Vec<u8>) -> MoverProbeChannelSection {
    use postretro_level_format::mover_probe_channel::{DirectRecordParts, MoverProbeChannelParts};
    MoverProbeChannelSection::assemble(
        MoverProbeChannelParts {
            affinity_dims: [1, 1, 1],
            direct: vec![DirectRecordParts {
                cell: 0,
                record: MoverDirectRecord {
                    namespace: MoverLightNamespace::BakeOnlyStaticLight,
                    carries_own_tile: true,
                    light_index: 0,
                    probe_mask: 1 | 1 << 33,
                },
                movers: vec![(7, q)],
                own_tiles: vec![F16_QUARTER; 2 * TILE],
            }],
            bounce: Vec::new(),
            depth: Vec::new(),
        },
        |_| u64::MAX,
        |mover_id| {
            Ok::<_, ()>(MoverRecord {
                mover_id,
                ramp_start: 0.0,
                ramp_end: 1.0,
                knots: vec![0.0, 0.5, 1.0],
            })
        },
    )
    .unwrap()
    .expect("a record")
}

/// A mover entry is two words, its slot and its first q byte past the
/// cell's terms: id 57 epoch 7 has no across marks, so the table carries no
/// across run. A mid pose's q is an ordinary stored byte, the 0 an enclosed
/// mid pose traces included, and the cell writes.
#[test]
fn a_mover_entry_is_its_slot_and_first_q_byte_and_a_dark_mid_pose_q_writes() {
    // Probe 33 is enclosed at the mid pose: its traced q there is 0.
    let section = three_pose_section(vec![0, 40, 255, 255, 0, 255]);
    let layout = MoverChannelLayout::build(&inputs(&section, None), false).unwrap();
    let words = layout.initial_words();
    let (entries, descriptors) = (words[4] as usize, words[6] as usize);
    assert_eq!(descriptors - entries, 2, "one mover entry of two words");
    assert_eq!(words[entries], 0, "the mover's slot");
    assert_eq!(
        words[entries + 1] as usize,
        2 * TILE * 2,
        "its q bytes follow the cell's two own tiles"
    );
    layout
        .held_writes(&section, &section.cell_slices(), |_, _| None)
        .expect("a dark mid-pose q writes");
}

/// Every direct term is checked finite, as bounce tiles are: an own tile
/// holding an infinite or NaN half is refused even where the table leaves its
/// record ungated, and so is a borrowed id-41 term.
#[test]
fn a_non_finite_own_or_borrowed_term_is_refused() {
    for bad in [0x7c00, 0xfc00, 0x7e00] {
        // A static light's own tile is gated; an animated-baked light's is
        // ungated without id 45.
        for (namespace, gated) in [
            (MoverLightNamespace::StaticLight, 1),
            (MoverLightNamespace::AnimatedBaked, 0),
        ] {
            let mut own = fixture_section(
                [1, 1, 1],
                &[record(
                    0,
                    namespace,
                    5,
                    Some(F16_QUARTER),
                    0b1,
                    vec![(7, 0, 255)],
                )],
            );
            own.own_tiles[3] = bad;
            let layout = MoverChannelLayout::build(&inputs(&own, None), false).unwrap();
            assert_eq!(layout.record_count(), gated);
            let error = layout
                .held_writes(&own, &own.cell_slices(), |_, _| None)
                .unwrap_err();
            assert!(error.to_string().contains("non-finite"), "{error}");
        }

        let mut family = StaticFamily::new(1, F16_QUARTER);
        family.tiles[5] = bad;
        let borrowed = fixture_section(
            [1, 1, 1],
            &[record(
                0,
                MoverLightNamespace::StaticLight,
                5,
                None,
                0b1,
                vec![(7, 0, 255)],
            )],
        );
        let rows = WholeTermRows::new(family.family(), &family.tiles);
        let layout =
            MoverChannelLayout::build(&inputs(&borrowed, Some(family.family())), false).unwrap();
        let error = layout
            .held_writes(&borrowed, &borrowed.cell_slices(), |cell, _| rows.row(cell))
            .unwrap_err();
        assert!(error.to_string().contains("non-finite"), "{error}");
    }
}

/// A resident direct block beside a streamed bounce block: a cell holding
/// both writes its direct payload at load, though its bounce tiles arrive
/// only with its clusters.
#[test]
fn a_direct_cell_writes_while_its_bounce_payload_streams() {
    let mut section = fixture_section(
        [1, 1, 1],
        &[record(
            0,
            MoverLightNamespace::BakeOnlyStaticLight,
            0,
            Some(F16_QUARTER),
            0b1,
            vec![(7, 0, 255)],
        )],
    );
    section.bounce_placement = MoverPayloadPlacement::Streamed;
    section.bounce_offsets = vec![0, 1];
    section.bounce_entries =
        vec![postretro_level_format::mover_probe_channel::MoverBounceEntry::termini(7, [0b1, 0])];
    let layout = MoverChannelLayout::build(&inputs(&section, None), false).unwrap();
    let writes = layout
        .held_writes(&section, &section.cell_slices(), |_, _| None)
        .expect("the direct payload is held");
    assert_eq!(writes.len(), 1);
}

/// Data half: records resolve by affinity row, never by stored slot,
/// so a re-tenanted slot composes its new row's own entries.
#[test]
fn records_resolve_by_affinity_row() {
    let section = fixture_section(
        [2, 1, 1],
        &[
            record(
                0,
                MoverLightNamespace::BakeOnlyStaticLight,
                0,
                Some(F16_QUARTER),
                0b1,
                vec![(7, 0, 255)],
            ),
            record(
                1,
                MoverLightNamespace::BakeOnlyStaticLight,
                1,
                Some(F16_EIGHTH),
                0b10,
                vec![(9, 0, 255)],
            ),
        ],
    );
    let layout = MoverChannelLayout::build(&inputs(&section, None), false).unwrap();
    assert_eq!(layout.plan_of_cell(0), Some(0));
    assert_eq!(layout.plan_of_cell(1), Some(1));
    assert_eq!(
        layout.rows().static_by_mover.rows(0),
        &[0],
        "mover 7: row 0 only"
    );
    assert_eq!(
        layout.rows().static_by_mover.rows(1),
        &[1],
        "mover 9: row 1 only"
    );
}

#[test]
fn no_section_lays_out_the_header_and_pass_b_descriptor_map_only() {
    let layout = MoverChannelLayout::empty(&[4, 9]);
    let words = layout.initial_words();
    assert_eq!(words[0], 0);
    assert_eq!(words[7], 2, "two descriptors");
    assert_eq!(&words[words[6] as usize..], &[4, 9]);
    assert!(layout.mover_ids().is_empty());
}

mod planner {
    //! The streamed planner's change tracking, lag and routing, for the direct
    //! passes and the indirect pass.
    use super::*;
    use crate::render::sh_streaming::compose_plan_test_support::PlannerHarness;

    /// Row 0: a static record of mover slot 0 (A) and slot 1 (B). Row 1:
    /// slot 0 only, static. Row 2: slot 1, an animated-baked light.
    fn rows() -> MoverChannelRows {
        let section = fixture_section(
            [3, 1, 1],
            &[
                record(
                    0,
                    MoverLightNamespace::BakeOnlyStaticLight,
                    0,
                    Some(F16_QUARTER),
                    0b1,
                    vec![(10, 0, 255), (20, 0, 255)],
                ),
                record(
                    1,
                    MoverLightNamespace::BakeOnlyStaticLight,
                    1,
                    Some(F16_QUARTER),
                    0b1,
                    vec![(10, 0, 255)],
                ),
                record(
                    2,
                    MoverLightNamespace::AnimatedBaked,
                    0,
                    Some(F16_QUARTER),
                    0b1,
                    vec![(20, 0, 255)],
                ),
            ],
        );
        let animated = TermFamily {
            name: "id 45",
            valid_probe_masks: &[u64::MAX; 3],
            cell_levels: &[0; 3],
            affinity_offsets: &[0, 0, 0, 0],
            affinity_lights: &[],
        };
        let layout = MoverChannelLayout::build(
            &MoverChannelInputs {
                section: Some(&section),
                entity_shadow_lights: &[],
                static_terms: None,
                animated_terms: Some(animated),
                animation_descriptor_indices: &[0],
                indirect_descriptor_indices: &[],
            },
            false,
        )
        .unwrap();
        let mut rows = layout.rows().clone();
        // Mover B (slot 1) also changes bounce at row 2; A changes none.
        rows.bounce_by_mover = super::super::layout::MoverRows::from_sets(vec![vec![], vec![2]]);
        rows
    }

    fn harness() -> PlannerHarness {
        let mut harness = PlannerHarness::new(4);
        harness.observe_resident(&[0, 1, 2]);
        // Settle every row once.
        harness.frame(true, &[], &[], &MoverChannelRows::default());
        harness.commit_all();
        harness
    }

    /// A frame with no t′ change composes no channel row; a
    /// travelling mover (B, slot 1) composes only its rows; a row it shares
    /// with a held mover is among them, and a row only the held mover
    /// carries stays current.
    #[test]
    fn only_the_travelling_movers_rows_recompose() {
        let rows = rows();
        let mut harness = harness();
        let plan = harness.frame(true, &[0, 1, 2], &[], &rows);
        assert!(plan.static_rows.is_empty() && plan.animated_rows.is_empty());
        let plan = harness.frame(true, &[0, 1, 2], &[1], &rows);
        assert_eq!(plan.static_rows, vec![0], "B's static row, shared with A");
        assert_eq!(
            plan.animated_rows,
            vec![0, 2],
            "Pass B: B's animated row, and Pass A's planned row after it"
        );
    }

    /// Entries route to the passes they feed. A static-only mover (A)
    /// stales Pass A, which then schedules Pass B at those rows; it never
    /// touches an animated-only row.
    #[test]
    fn a_static_only_mover_composes_pass_a_then_pass_b_at_its_rows() {
        let rows = rows();
        let mut harness = harness();
        let plan = harness.frame(true, &[0, 1, 2], &[0], &rows);
        assert_eq!(plan.static_rows, vec![0, 1]);
        assert_eq!(plan.animated_rows, vec![0, 1]);
    }

    /// A row outside the view gate lags and composes
    /// the frame it re-enters; a change on a frame that records no compose
    /// composes on the next recording frame though t′ no longer moves.
    #[test]
    fn a_change_outside_the_gate_or_unrecorded_composes_later() {
        let rows = rows();
        let mut harness = harness();
        let plan = harness.frame(true, &[1], &[0], &rows);
        assert_eq!(plan.static_rows, vec![1], "row 0 is outside the gate");
        harness.commit_all();
        let plan = harness.frame(true, &[0, 1], &[], &rows);
        assert_eq!(plan.static_rows, vec![0], "row 0 re-enters and composes");
        harness.commit_all();

        let _ = harness.frame(false, &[0, 1, 2], &[0], &rows);
        let plan = harness.frame(true, &[0, 1, 2], &[], &rows);
        assert_eq!(
            plan.static_rows,
            vec![0, 1],
            "the unrecorded change is kept"
        );
    }

    /// Indirect: a travelling mover recomposes in the indirect
    /// pass only the rows its bounce entries name; a mover with no bounce
    /// entry stales no indirect row, and a frame with no t′ change none.
    #[test]
    fn only_a_travelling_movers_bounce_rows_recompose_indirect() {
        let rows = rows();
        let mut harness = harness();
        let plan = harness.frame(true, &[0, 1, 2], &[], &rows);
        assert!(
            plan.indirect_rows.is_empty(),
            "no t′ change, no indirect row"
        );
        let plan = harness.frame(true, &[0, 1, 2], &[1], &rows);
        assert_eq!(plan.indirect_rows, vec![2], "B's bounce row only");
        assert_eq!(plan.static_rows, vec![0], "B's direct rows as before");
        harness.commit_all();
        let plan = harness.frame(true, &[0, 1, 2], &[0], &rows);
        assert!(
            plan.indirect_rows.is_empty(),
            "A carries no bounce entry: the indirect pass composes nothing"
        );
    }

    /// Indirect: a bounce change outside the gate lags to the frame
    /// the row re-enters; one on a frame recording no compose is kept.
    #[test]
    fn a_bounce_change_outside_the_gate_or_unrecorded_composes_later() {
        let rows = rows();
        let mut harness = harness();
        let plan = harness.frame(true, &[0, 1], &[1], &rows);
        assert!(plan.indirect_rows.is_empty(), "row 2 is outside the gate");
        harness.commit_all();
        let plan = harness.frame(true, &[0, 1, 2], &[], &rows);
        assert_eq!(plan.indirect_rows, vec![2], "row 2 re-enters and composes");
        harness.commit_all();

        let _ = harness.frame(false, &[0, 1, 2], &[1], &rows);
        let plan = harness.frame(true, &[0, 1, 2], &[], &rows);
        assert_eq!(plan.indirect_rows, vec![2], "the unrecorded change is kept");
    }

    // A light's curve or promotion weight raises no mover trigger, yet the
    // direct rows carrying its gated term recompose through their own
    // triggers: proved on the real membership in
    // `sh_streaming/contributing_rows_tests.rs`
    // (`a_light_change_recomposes_its_gated_direct_rows_without_a_mover_trigger`)
    // over [`light_trigger_rows`].
}

/// Rows over a 4×1×1 affinity grid for the light-trigger proof, all carried
/// by mover 7 (slot 0): row 0 a bake-only record (never promotes), row 1 a
/// namespace-0 record whose light holds selection slot 0 (promotable), row 2
/// an animated-baked record, and row 3 a bounce entry.
pub(in crate::render) fn light_trigger_rows() -> (MoverChannelRows, GatedLightRows) {
    let section = fixture_section(
        [4, 1, 1],
        &[
            record(
                0,
                MoverLightNamespace::BakeOnlyStaticLight,
                0,
                Some(F16_QUARTER),
                0b1,
                vec![(7, 0, 255)],
            ),
            record(
                1,
                MoverLightNamespace::StaticLight,
                5,
                Some(F16_QUARTER),
                0b1,
                vec![(7, 0, 255)],
            ),
            record(
                2,
                MoverLightNamespace::AnimatedBaked,
                0,
                Some(F16_QUARTER),
                0b1,
                vec![(7, 0, 255)],
            ),
        ],
    );
    let animated = TermFamily {
        name: "id 45",
        valid_probe_masks: &[u64::MAX; 4],
        cell_levels: &[0; 4],
        affinity_offsets: &[0; 5],
        affinity_lights: &[],
    };
    let layout = MoverChannelLayout::build(
        &MoverChannelInputs {
            section: Some(&section),
            entity_shadow_lights: &[5],
            static_terms: None,
            animated_terms: Some(animated),
            animation_descriptor_indices: &[0],
            indirect_descriptor_indices: &[],
        },
        false,
    )
    .expect("the light-trigger fixture lays out");
    let mut rows = layout.rows().clone();
    rows.bounce_by_mover = super::layout::MoverRows::from_sets(vec![vec![3]]);
    assert_eq!(rows.animated, [2]);
    let gated = layout.gated_light_rows().clone();
    assert_eq!(gated.static_direct, [(0, 1)]);
    assert_eq!(gated.animated_direct, [(0, 2)]);
    (rows, gated)
}

mod arrival {
    //! A streamed direct payload checked on arrival against the whole load:
    //! the same id-57 bytes are accepted or refused alike, every record
    //! checked whether the table gates it or not.
    use super::super::{ClusterTermRows, MoverChannelResources};
    use super::*;
    use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip};
    use crate::render::sh_residency::ShAllocationLedger;
    use postretro_level_format::mover_probe_channel::MoverStreamedRow;

    /// Cell 0: a record borrowing from id 41, ungated with no id 41, so the
    /// table plans nothing there. Cell 1: a gated bake-only record.
    fn held() -> MoverProbeChannelSection {
        fixture_section(
            [2, 1, 1],
            &[
                record(
                    0,
                    MoverLightNamespace::StaticLight,
                    5,
                    None,
                    0b11,
                    vec![(7, 0, 255)],
                ),
                record(
                    1,
                    MoverLightNamespace::BakeOnlyStaticLight,
                    0,
                    Some(F16_QUARTER),
                    0b1,
                    vec![(7, 0, 255)],
                ),
            ],
        )
    }

    /// `held` with its direct payload streamed, and each listed cell's id-50
    /// direct bytes: its q bytes, then its own tiles little-endian.
    fn streamed(
        held: &MoverProbeChannelSection,
    ) -> (MoverProbeChannelSection, Vec<(u32, Vec<u8>)>) {
        let slices = held.cell_slices();
        let rows = held
            .cells
            .iter()
            .zip(&slices)
            .map(|(listed, slices)| {
                let mut bytes = held.visibility[slices.visibility.clone()].to_vec();
                bytes.extend(
                    held.own_tiles[slices.own_tiles.clone()]
                        .iter()
                        .flat_map(|half| half.to_le_bytes()),
                );
                (listed.cell, bytes)
            })
            .collect();
        let mut section = held.clone();
        section.direct_placement = MoverPayloadPlacement::Streamed;
        section.visibility.clear();
        section.own_tiles.clear();
        (section, rows)
    }

    /// The whole load's verdict on `held`, then a streamed level's on one
    /// cluster bringing every cell's row.
    fn verdicts(ctx: &GpuCtx, held: &MoverProbeChannelSection) -> [Result<(), String>; 2] {
        let mut ledger = ShAllocationLedger::new();
        let whole = MoverChannelResources::new(
            &ctx.device,
            &inputs(held, None),
            false,
            |_, _| None,
            &mut ledger,
        )
        .map(|_| ())
        .map_err(|error| error.to_string());
        let (section, rows) = streamed(held);
        let mut channel = MoverChannelResources::new(
            &ctx.device,
            &inputs(&section, None),
            true,
            |_, _| None,
            &mut ledger,
        )
        .expect("the streamed structure lays out");
        let cluster = ClusterTermRows {
            channel_rows: rows
                .iter()
                .map(|(cell, bytes)| MoverStreamedRow {
                    cell: *cell,
                    direct: bytes,
                    bounce: &[],
                })
                .collect(),
            ..ClusterTermRows::default()
        };
        let first: Vec<u32> = rows.iter().map(|(cell, _)| *cell).collect();
        let arrival = channel
            .stage_checked(&cluster, &first)
            .map(|_| ())
            .map_err(|error| error.to_string());
        [whole, arrival]
    }

    /// A mask that is not tight on a record the table leaves ungated, in a
    /// cell it plans nothing for, and a non-finite own tile, are refused on
    /// arrival exactly as the whole load refuses them; the same payload
    /// intact is accepted by both.
    #[test]
    fn arrival_checks_every_record_as_the_whole_load_does() {
        let Some(ctx) = gpu_or_skip("arrival_checks_every_record_as_the_whole_load_does") else {
            return;
        };
        for verdict in verdicts(&ctx, &held()) {
            assert_eq!(verdict, Ok(()));
        }

        // Cell 0's second masked probe now stores 255 at both termini.
        let mut untight = held();
        untight.visibility[2] = 255;
        untight.visibility[3] = 255;
        for verdict in verdicts(&ctx, &untight) {
            let error = verdict.unwrap_err();
            assert!(error.contains("not tight"), "{error}");
        }

        let mut non_finite = held();
        non_finite.own_tiles[3] = 0x7e00;
        for verdict in verdicts(&ctx, &non_finite) {
            let error = verdict.unwrap_err();
            assert!(error.contains("non-finite"), "{error}");
        }
    }

    /// Cell 0: one direct record, gated by mover 7, either borrowing id 41's
    /// term (AlphaLights 5) or holding its own tile, and mover 7's bounce
    /// state at probe 0's D₀, its tiles streamed: a resident direct block
    /// beside a streamed bounce block.
    fn streamed_bounce(borrows_id_41: bool) -> MoverProbeChannelSection {
        let (namespace, light, own_tile) = if borrows_id_41 {
            (MoverLightNamespace::StaticLight, 5, None)
        } else {
            (
                MoverLightNamespace::BakeOnlyStaticLight,
                0,
                Some(F16_QUARTER),
            )
        };
        let mut section = fixture_section(
            [1, 1, 1],
            &[record(
                0,
                namespace,
                light,
                own_tile,
                0b1,
                vec![(7, 0, 255)],
            )],
        );
        section.bounce_placement = MoverPayloadPlacement::Streamed;
        section.bounce_offsets = vec![0, 1];
        section.bounce_entries = vec![
            postretro_level_format::mover_probe_channel::MoverBounceEntry::termini(7, [0b1, 0]),
        ];
        section
    }

    /// Cell 0's id-50 bounce bytes: one tile of a quarter, `bad` at half 3.
    fn bounce_bytes(bad: Option<u16>) -> Vec<u8> {
        let mut halves = vec![F16_QUARTER; TILE];
        if let Some(bad) = bad {
            halves[3] = bad;
        }
        halves.iter().flat_map(|half| half.to_le_bytes()).collect()
    }

    fn bounce_row(bytes: &[u8]) -> ClusterTermRows<'_> {
        ClusterTermRows {
            channel_rows: vec![MoverStreamedRow {
                cell: 0,
                direct: &[],
                bounce: bytes,
            }],
            ..ClusterTermRows::default()
        }
    }

    /// `section` laid out as a streamed level lays it out: its pools hold
    /// the whole payload from load.
    fn streamed_channel<'a>(
        ctx: &GpuCtx,
        section: &'a MoverProbeChannelSection,
        static_terms: Option<TermFamily<'a>>,
    ) -> MoverChannelResources {
        let mut ledger = ShAllocationLedger::new();
        MoverChannelResources::new(
            &ctx.device,
            &inputs(section, static_terms),
            true,
            |_, _| None,
            &mut ledger,
        )
        .expect("the streamed structure lays out")
    }

    /// Each arriving copy of a cell's bounce bytes is checked finite, as the
    /// whole load checks every bounce tile: the copy that places the cell,
    /// and a later cluster's copy of a cell already resident.
    #[test]
    fn every_arriving_copy_of_a_cells_bounce_bytes_is_checked_finite() {
        let Some(ctx) =
            gpu_or_skip("every_arriving_copy_of_a_cells_bounce_bytes_is_checked_finite")
        else {
            return;
        };
        let section = streamed_bounce(false);
        let (finite, bad) = (bounce_bytes(None), bounce_bytes(Some(0x7e00)));

        let mut channel = streamed_channel(&ctx, &section, None);
        let error = channel.stage_checked(&bounce_row(&bad), &[0]).unwrap_err();
        assert!(error.to_string().contains("non-finite"), "{error}");

        let writes = channel
            .stage_checked(&bounce_row(&finite), &[0])
            .expect("the first copy places the cell");
        channel.commit_cluster(&writes);
        let error = channel.stage_checked(&bounce_row(&bad), &[]).unwrap_err();
        assert!(
            error.to_string().contains("non-finite"),
            "a resident cell's later copy is checked too: {error}"
        );
    }

    /// A cluster that fails after staging frees only the ranges it placed.
    /// A cell already resident, re-referenced while its release is pending,
    /// keeps its range, so the pending release still frees it (and writes
    /// its not-resident base word) rather than finding nothing placed.
    #[test]
    fn undoing_a_cluster_frees_only_the_ranges_it_placed() {
        let Some(ctx) = gpu_or_skip("undoing_a_cluster_frees_only_the_ranges_it_placed") else {
            return;
        };
        let section = streamed_bounce(false);
        let bytes = bounce_bytes(None);
        let payload = bytes.len() as u64;
        let mut channel = streamed_channel(&ctx, &section, None);

        let fresh = channel
            .stage_checked(&bounce_row(&bytes), &[0])
            .expect("the cell places");
        assert_eq!(channel.pool_bytes().1, payload);
        channel.undo_cluster(&fresh);
        assert_eq!(channel.pool_bytes().1, 0, "a fresh placement is undone");

        let first = channel
            .stage_checked(&bounce_row(&bytes), &[0])
            .expect("the cell places");
        channel.commit_cluster(&first);
        // Its last cluster left (release pending); another references it
        // again, then fails a later install step.
        let again = channel
            .stage_checked(&bounce_row(&bytes), &[0])
            .expect("the resident range is found");
        channel.undo_cluster(&again);
        assert_eq!(
            channel.pool_bytes().1,
            payload,
            "the range the cell held before the cluster stays placed"
        );

        let mut batch = crate::render::uploads::StagedUploads::from_scratch(Vec::new(), 0);
        channel
            .release_cell_into(&mut batch, 0)
            .expect("the pending release flushes");
        assert_eq!(channel.pool_bytes().1, 0, "the release frees it");
    }

    /// A whole direct cell waiting for its borrowed id-41 term writes from
    /// its held direct payload alone when the term arrives, though its bounce
    /// block streams and the cluster brings no id-57 row for it.
    #[test]
    fn a_waiting_direct_cell_writes_beside_a_streamed_bounce_block() {
        let Some(ctx) = gpu_or_skip("a_waiting_direct_cell_writes_beside_a_streamed_bounce_block")
        else {
            return;
        };
        let section = streamed_bounce(true);
        let family = StaticFamily::new(1, F16_QUARTER);
        let whole = WholeTermRows::new(family.family(), &family.tiles);
        let term = whole.row(0).expect("id 41 holds cell 0");
        let mut channel = streamed_channel(&ctx, &section, Some(family.family()));
        assert!(channel.wants_terms(&[]), "cell 0 waits for its id-41 term");
        let rows = ClusterTermRows {
            static_rows: vec![super::super::ClusterSparseRow {
                cell: 0,
                entry_offsets: term.entry_offsets,
                tiles: term.tiles,
            }],
            ..ClusterTermRows::default()
        };
        let writes = channel
            .stage_checked(&rows, &[])
            .expect("the held direct payload writes with no bounce bytes");
        channel.commit_cluster(&writes);
        assert!(!channel.wants_terms(&[]), "the cell is written");
    }

    /// A whole direct cell marked written when its install was placed, then
    /// dropped by a generation reset before its writes landed, is handed
    /// back: the next session's cluster carrying its term writes it.
    #[test]
    fn a_whole_direct_cell_a_reset_dropped_is_written_by_the_next_carrier() {
        let Some(ctx) =
            gpu_or_skip("a_whole_direct_cell_a_reset_dropped_is_written_by_the_next_carrier")
        else {
            return;
        };
        let section = streamed_bounce(true);
        let family = StaticFamily::new(1, F16_QUARTER);
        let whole = WholeTermRows::new(family.family(), &family.tiles);
        let term = whole.row(0).expect("id 41 holds cell 0");
        let mut channel = streamed_channel(&ctx, &section, Some(family.family()));
        let rows = ClusterTermRows {
            static_rows: vec![super::super::ClusterSparseRow {
                cell: 0,
                entry_offsets: term.entry_offsets,
                tiles: term.tiles,
            }],
            ..ClusterTermRows::default()
        };
        // The first carrier is placed: the cell is marked, so no carrier
        // placed behind it writes it again.
        let first = channel.stage_checked(&rows, &[]).expect("the cell places");
        let marked = channel.commit_cluster(&first);
        assert_eq!(marked.len(), 1, "the placement marked the cell");
        assert!(!channel.wants_terms(&[]), "marked at placement");
        // A reset drops the first install before it lands: the cell goes
        // back, and the next session's carrier writes it.
        channel.hand_back_cells(&marked);
        assert!(channel.wants_terms(&[]), "the cell waits again");
        let next = channel.stage_checked(&rows, &[]).expect("the cell places");
        assert_eq!(
            channel.commit_cluster(&next),
            marked,
            "the next carrier writes the handed-back cell"
        );
        assert!(!channel.wants_terms(&[]), "written once more");
        channel.hand_back_cells(&[]);
        assert!(
            !channel.wants_terms(&[]),
            "nothing handed back stays written"
        );
    }

    /// The checker a session takes is built from load facts: one taken
    /// after the last waiting whole cell was marked, as a session replacing
    /// another takes it before the reset drain hands that cell back, still
    /// checks the borrowed id-41 terms the handed-back cell's next carrier
    /// brings, so its chunk arrives with a verdict and places. Run with the
    /// whole direct table alone, where marking the last cell leaves no
    /// streamed cell, and beside a pooled bounce table.
    #[test]
    fn a_checker_taken_before_a_hand_back_checks_the_handed_back_cell() {
        let Some(ctx) =
            gpu_or_skip("a_checker_taken_before_a_hand_back_checks_the_handed_back_cell")
        else {
            return;
        };
        let direct_only = fixture_section(
            [1, 1, 1],
            &[record(
                0,
                MoverLightNamespace::StaticLight,
                5,
                None,
                0b1,
                vec![(7, 0, 255)],
            )],
        );
        let family = StaticFamily::new(1, F16_QUARTER);
        let whole = WholeTermRows::new(family.family(), &family.tiles);
        let term = whole.row(0).expect("id 41 holds cell 0");
        let mut bad_family = StaticFamily::new(1, F16_QUARTER);
        bad_family.tiles[3] = 0x7e00;
        let bad_whole = WholeTermRows::new(bad_family.family(), &bad_family.tiles);
        let bad_term = bad_whole.row(0).expect("id 41 holds cell 0");
        fn carrier(term: super::super::layout::TermRow<'_>) -> ClusterTermRows<'_> {
            ClusterTermRows {
                static_rows: vec![super::super::ClusterSparseRow {
                    cell: 0,
                    entry_offsets: term.entry_offsets,
                    tiles: term.tiles,
                }],
                ..ClusterTermRows::default()
            }
        }
        let (rows, bad_rows) = (carrier(term), carrier(bad_term));
        for (name, section, pooled) in [
            ("whole direct alone", direct_only, false),
            ("beside a pooled bounce table", streamed_bounce(true), true),
        ] {
            let mut channel = streamed_channel(&ctx, &section, Some(family.family()));
            assert_eq!(channel.pool_bytes().0 > 0, pooled, "{name}");
            let first = channel
                .stage_checked(&rows, &[])
                .unwrap_or_else(|error| panic!("{name}: the cell places: {error}"));
            let marked = channel.commit_cluster(&first);
            assert_eq!(marked.len(), 1, "{name}: the last waiting cell is marked");
            assert_eq!(
                channel.has_streamed_cells(),
                pooled,
                "{name}: only a pool is left to bring now"
            );

            // The replacing session takes its checker here, then the reset
            // drain drops the install and hands the cell back.
            let checks = channel
                .cell_checks()
                .unwrap_or_else(|| panic!("{name}: the level's chunks carry checks"));
            assert!(checks.reads_terms(), "{name}: borrowed terms are read");
            channel.hand_back_cells(&marked);
            assert!(channel.wants_terms(&[]), "{name}: the cell waits again");
            assert!(channel.checks_streamed_chunks(), "{name}: a verdict is due");

            let error = checks.check_rows(&bad_rows).unwrap_err();
            assert!(
                error.to_string().contains("borrows a non-finite term"),
                "{name}: the session's checker reads the borrowed term: {error}"
            );
            checks
                .check_rows(&rows)
                .unwrap_or_else(|error| panic!("{name}: a valid carrier passes: {error}"));
            let next = channel
                .stage_cluster(&rows, &[])
                .unwrap_or_else(|error| panic!("{name}: the checked carrier places: {error}"));
            assert_eq!(
                channel.commit_cluster(&next),
                marked,
                "{name}: the checked carrier writes the handed-back cell"
            );
        }
    }

    /// A streamed load whose id-40 selection the loader cleared still lists
    /// id 41's metadata, but the table reads no id-41 term: its ledger row
    /// names no id-41 source. With the selection, it does.
    #[test]
    fn a_cleared_selection_ledgers_no_id_41_source() {
        use crate::render::residency::ResidencySource;
        let Some(ctx) = gpu_or_skip("a_cleared_selection_ledgers_no_id_41_source") else {
            return;
        };
        let section = streamed_bounce(true);
        let family = StaticFamily::new(1, F16_QUARTER);
        for (lights, sourced) in [(&[][..], false), (&[5][..], true)] {
            let mut ledger = ShAllocationLedger::new();
            MoverChannelResources::new(
                &ctx.device,
                &MoverChannelInputs {
                    entity_shadow_lights: lights,
                    ..inputs(&section, Some(family.family()))
                },
                true,
                |_, _| None,
                &mut ledger,
            )
            .expect("the streamed structure lays out");
            let report = ledger.finish();
            let table = report
                .allocations
                .iter()
                .find(|allocation| allocation.name == "mover_channel_table")
                .expect("the table is ledgered");
            assert_eq!(
                table.sources.contains(&ResidencySource::Section(41)),
                sourced,
                "selection {lights:?}: {:?}",
                table.sources
            );
        }
    }
}
