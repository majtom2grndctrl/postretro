//! Pure read scheduling for the shared issuer: tier, load, offset order, coalescing.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::ops::Range;

use super::load::LoadOrder;
use super::request::{ReadTier, StreamResource};

/// Largest run of unrequested bytes one SH read may cover and discard.
pub(crate) const COALESCE_MAX_GAP_BYTES: u64 = 256 * 1024;
/// Largest span one coalesced read may cover. A single range above it is
/// read alone.
pub(crate) const COALESCE_MAX_SPAN_BYTES: u64 = 16 * 1024 * 1024;

/// One unread range as the planner sees it: its load, route, resource, tier,
/// and absolute file range. A multi-range request contributes one slot per
/// unread range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RangeSlot {
    pub(crate) load: LoadOrder,
    /// The registered route's id: a read serves one route.
    pub(crate) route: u64,
    pub(crate) resource: StreamResource,
    pub(crate) tier: ReadTier,
    pub(crate) range: Range<u64>,
}

/// One physical read: its resource, the file span, and the slots it serves,
/// by index into the planner's input, in ascending offset order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadPlan {
    pub(crate) resource: StreamResource,
    pub(crate) span: Range<u64>,
    pub(crate) members: Vec<usize>,
}

impl ReadPlan {
    /// Span bytes that belong to no member range; they are read and discarded.
    pub(crate) fn gap_bytes(&self, slots: &[RangeSlot]) -> u64 {
        let range_bytes: u64 = self
            .members
            .iter()
            .map(|&index| range_len(&slots[index].range))
            .sum();
        range_len(&self.span).saturating_sub(range_bytes)
    }
}

/// Largest run of unrequested bytes one read of `resource` may cover. Lightmap
/// blocks and probe tiles merge only byte-contiguous ranges, so the bytes
/// read from ids 22, 42 and 54 are exactly the requested items (and id 22's
/// index).
const fn max_gap_bytes(resource: StreamResource) -> u64 {
    match resource {
        StreamResource::Sh => COALESCE_MAX_GAP_BYTES,
        StreamResource::LightmapBlock | StreamResource::ReflectionProbe => 0,
    }
}

/// Plans the next physical read. The mandatory tier, across every load and
/// resource, is served first whenever it has any pending range, so optional
/// work never delays it; within a tier the first load in [`LoadOrder`] is
/// served alone, since the offsets of two files do not compare. Within that
/// load's tier the lowest offset starts the read, and the ranges that follow
/// it in offset order merge while they belong to the same route and the
/// resource's gap cap and the span cap hold. Offset ties keep slot order.
pub(crate) fn plan_next_read(slots: &[RangeSlot]) -> Option<ReadPlan> {
    let precedence = |slot: &RangeSlot| (slot.tier, slot.load);
    let first_served = slots.iter().map(precedence).min()?;
    let mut in_tier: Vec<usize> = (0..slots.len())
        .filter(|&index| precedence(&slots[index]) == first_served)
        .collect();
    in_tier.sort_by_key(|&index| (slots[index].range.start, slots[index].range.end));
    let (&first, rest) = in_tier.split_first()?;
    let RangeSlot {
        route, resource, ..
    } = slots[first];
    let max_gap = max_gap_bytes(resource);
    let mut span = slots[first].range.clone();
    let mut members = vec![first];
    for &index in rest {
        let slot = &slots[index];
        let gap = slot.range.start.saturating_sub(span.end);
        let merged_end = span.end.max(slot.range.end);
        if slot.route != route || gap > max_gap || merged_end - span.start > COALESCE_MAX_SPAN_BYTES
        {
            break;
        }
        span.end = merged_end;
        members.push(index);
    }
    Some(ReadPlan {
        resource,
        span,
        members,
    })
}

/// Splits one span read into per-range buffers, in the order of `ranges`.
/// A read serving one range that fills the span moves the buffer unchanged.
pub(crate) fn split_span(span: &Range<u64>, bytes: Vec<u8>, ranges: &[Range<u64>]) -> Vec<Vec<u8>> {
    if let [only] = ranges
        && *only == *span
    {
        return vec![bytes];
    }
    ranges
        .iter()
        .map(|range| {
            let start = usize::try_from(range.start - span.start).expect("span fits memory");
            let end = usize::try_from(range.end - span.start).expect("span fits memory");
            bytes[start..end].to_vec()
        })
        .collect()
}

fn range_len(range: &Range<u64>) -> u64 {
    range.end.saturating_sub(range.start)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streaming::load::{LoadRank, StreamLoad};
    use std::sync::LazyLock;

    static RUNNING: LazyLock<LoadOrder> =
        LazyLock::new(|| StreamLoad::new(LoadRank::Running, None).order());

    fn slot_at(resource: StreamResource, tier: ReadTier, start: u64, len: u64) -> RangeSlot {
        RangeSlot {
            load: *RUNNING,
            route: resource.index() as u64,
            resource,
            tier,
            range: start..start + len,
        }
    }

    fn tier(mandatory: bool) -> ReadTier {
        if mandatory {
            ReadTier::Mandatory
        } else {
            ReadTier::Optional
        }
    }

    fn slot(mandatory: bool, start: u64, len: u64) -> RangeSlot {
        slot_at(StreamResource::Sh, tier(mandatory), start, len)
    }

    /// Drains `slots` through the planner the way the issuer does, returning
    /// the member indices of each physical read in issue order.
    fn drain_order(slots: &[RangeSlot]) -> Vec<Vec<usize>> {
        let mut remaining: Vec<usize> = (0..slots.len()).collect();
        let mut reads = Vec::new();
        while !remaining.is_empty() {
            let view: Vec<RangeSlot> = remaining.iter().map(|&i| slots[i].clone()).collect();
            let plan = plan_next_read(&view).expect("nonempty pending set");
            let issued: Vec<usize> = plan.members.iter().map(|&i| remaining[i]).collect();
            remaining.retain(|index| !issued.contains(index));
            reads.push(issued);
        }
        reads
    }

    #[test]
    fn empty_pending_set_plans_nothing() {
        assert_eq!(plan_next_read(&[]), None);
    }

    #[test]
    fn shuffled_tiers_drain_mandatory_first_then_optional_each_ascending() {
        let far = COALESCE_MAX_GAP_BYTES * 4;
        let slots = [
            slot(false, 2 * far, 10),
            slot(true, 5 * far, 10),
            slot(false, 0, 10),
            slot(true, far, 10),
            slot(false, 6 * far, 10),
            slot(true, 3 * far, 10),
            slot(false, 4 * far, 10),
        ];
        assert_eq!(
            drain_order(&slots),
            vec![
                vec![3],
                vec![5],
                vec![1],
                vec![2],
                vec![0],
                vec![6],
                vec![4]
            ]
        );
    }

    #[test]
    fn a_lower_offset_optional_chunk_never_precedes_pending_mandatory_work() {
        let slots = [slot(false, 0, 10), slot(true, 1 << 30, 10)];
        let plan = plan_next_read(&slots).unwrap();
        assert_eq!(plan.members, vec![1]);
    }

    #[test]
    fn coalescing_never_pulls_the_other_tier_into_a_read() {
        // The optional chunk sits in the gap between two mandatory chunks.
        let slots = [slot(true, 0, 10), slot(false, 10, 10), slot(true, 20, 10)];
        let plan = plan_next_read(&slots).unwrap();
        assert_eq!(plan.members, vec![0, 2]);
        assert_eq!(plan.span, 0..30);
        assert_eq!(plan.gap_bytes(&slots), 10);
    }

    #[test]
    fn coalescing_stops_at_a_range_of_another_resource() {
        let lightmap = slot_at(StreamResource::LightmapBlock, ReadTier::Mandatory, 10, 10);
        let slots = [slot(true, 0, 10), lightmap, slot(true, 20, 10)];
        let plan = plan_next_read(&slots).unwrap();
        assert_eq!(plan.resource, StreamResource::Sh);
        assert_eq!(plan.members, vec![0]);
        assert_eq!(
            drain_order(&slots),
            vec![vec![0], vec![1], vec![2]],
            "each read starts at the lowest pending offset"
        );
    }

    // AC 30: a mandatory probe range is read before an optional range of any
    // resource, even one at a lower offset; probe ranges merge only when
    // byte-contiguous, never with another resource's.
    #[test]
    fn a_mandatory_probe_read_issues_before_optional_reads_of_every_resource() {
        let at = |resource, mandatory, start, len| slot_at(resource, tier(mandatory), start, len);
        use StreamResource::{LightmapBlock as Lm, ReflectionProbe as Pr, Sh};
        let slots = [
            at(Sh, false, 0, 10),
            at(Lm, false, 20, 10),
            at(Pr, true, 1_000, 10),
            at(Pr, true, 1_010, 10),
            at(Pr, true, 1_021, 10),
            at(Pr, false, 40, 10),
        ];
        let plan = plan_next_read(&slots).unwrap();
        assert_eq!(plan.resource, Pr);
        assert_eq!(plan.members, vec![2, 3], "byte-contiguous only");
        assert_eq!(plan.gap_bytes(&slots), 0);
        assert_eq!(
            drain_order(&slots),
            vec![vec![2, 3], vec![4], vec![0], vec![1], vec![5]]
        );
    }

    #[test]
    fn chunks_within_the_gap_cap_merge_and_one_byte_more_splits() {
        let at_cap = [
            slot(true, 0, 100),
            slot(true, 100 + COALESCE_MAX_GAP_BYTES, 50),
        ];
        let plan = plan_next_read(&at_cap).unwrap();
        assert_eq!(plan.members, vec![0, 1]);
        assert_eq!(plan.span, 0..150 + COALESCE_MAX_GAP_BYTES);
        assert_eq!(plan.gap_bytes(&at_cap), COALESCE_MAX_GAP_BYTES);

        let over_cap = [
            slot(true, 0, 100),
            slot(true, 101 + COALESCE_MAX_GAP_BYTES, 50),
        ];
        assert_eq!(plan_next_read(&over_cap).unwrap().members, vec![0]);
    }

    // Lightmap reads never discard bytes: a range one byte past the last one
    // starts a new read, while an adjacent range joins it.
    #[test]
    fn lightmap_ranges_merge_only_when_byte_contiguous() {
        let lightmap = |start, len| {
            slot_at(
                StreamResource::LightmapBlock,
                ReadTier::Mandatory,
                start,
                len,
            )
        };
        let slots = [lightmap(0, 100), lightmap(100, 50), lightmap(151, 10)];
        let plan = plan_next_read(&slots).unwrap();
        assert_eq!(plan.members, vec![0, 1]);
        assert_eq!(plan.span, 0..150);
        assert_eq!(plan.gap_bytes(&slots), 0);
        assert_eq!(drain_order(&slots), vec![vec![0, 1], vec![2]]);
    }

    #[test]
    fn merged_span_stops_at_the_span_cap() {
        let half = COALESCE_MAX_SPAN_BYTES / 2;
        let exact = [slot(true, 0, half), slot(true, half, half)];
        assert_eq!(plan_next_read(&exact).unwrap().members, vec![0, 1]);

        let over = [
            slot(true, 0, half),
            slot(true, half, half),
            slot(true, 2 * half, 1),
        ];
        let plan = plan_next_read(&over).unwrap();
        assert_eq!(plan.members, vec![0, 1]);
        assert_eq!(plan.span, 0..COALESCE_MAX_SPAN_BYTES);
    }

    #[test]
    fn a_chunk_larger_than_the_span_cap_is_read_alone() {
        let slots = [
            slot(true, 0, COALESCE_MAX_SPAN_BYTES + 1),
            slot(true, COALESCE_MAX_SPAN_BYTES + 1, 10),
        ];
        assert_eq!(drain_order(&slots), vec![vec![0], vec![1]]);
        let plan = plan_next_read(&slots).unwrap();
        assert_eq!(plan.span, 0..COALESCE_MAX_SPAN_BYTES + 1);
    }

    #[test]
    fn split_span_returns_exact_per_chunk_bytes_and_drops_gaps() {
        let bytes: Vec<u8> = (100..130).collect();
        let parts = split_span(&(100..130), bytes, &[100..105, 110..130]);
        assert_eq!(parts[0], (100..105).collect::<Vec<u8>>());
        assert_eq!(parts[1], (110..130).collect::<Vec<u8>>());
    }

    #[test]
    fn split_span_moves_a_single_full_span_chunk() {
        let bytes = vec![1, 2, 3];
        let pointer = bytes.as_ptr();
        let span = 7..10;
        let parts = split_span(&span, bytes, std::slice::from_ref(&span));
        assert_eq!(parts[0].as_ptr(), pointer, "no copy for a single chunk");
    }

    fn of_load(load: LoadOrder, route: u64, tier: ReadTier, start: u64) -> RangeSlot {
        RangeSlot {
            load,
            route,
            ..slot_at(StreamResource::Sh, tier, start, 10)
        }
    }

    // Tier goes before load, and load before offset.
    #[test]
    fn each_tier_serves_the_running_load_before_the_one_beside_it() {
        use ReadTier::{Mandatory, Optional};
        // The older load is the one beside, so only rank can order them.
        let beside = StreamLoad::new(LoadRank::Beside, None).order();
        let running = StreamLoad::new(LoadRank::Running, None).order();
        let far = COALESCE_MAX_GAP_BYTES * 4;
        let slots = [
            of_load(beside, 1, Optional, 0),
            of_load(running, 2, Optional, 6 * far),
            of_load(beside, 1, Mandatory, far),
            of_load(running, 2, Mandatory, 7 * far),
        ];
        assert_eq!(drain_order(&slots), [[3], [2], [1], [0]]);
    }

    #[test]
    fn byte_contiguous_and_equal_ranges_of_two_loads_never_merge() {
        let first = StreamLoad::new(LoadRank::Running, None).order();
        let second = StreamLoad::new(LoadRank::Running, None).order();
        let tier = ReadTier::Mandatory;
        let slots = [
            of_load(second, 2, tier, 0),
            of_load(first, 1, tier, 0),
            of_load(first, 1, tier, 10),
            of_load(second, 2, tier, 10),
        ];
        assert_eq!(drain_order(&slots), [[1, 2], [0, 3]]);
    }
}
