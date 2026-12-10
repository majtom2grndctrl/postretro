// The per-cell fit's drop loop for one probe class: while a camera cell's fit set passes the class's ceiling, drop the smallest-area droppable probe among the over-full cells' sets.
// See: context/lib/resource_management.md §5.1 (Drops and cap), §5.3

use super::super::placement::tied;

/// One class's ceiling over every camera cell's fit set.
pub(crate) struct ClassSets<'a> {
    /// Each camera cell's fit set in this class, `(camera cell, probes
    /// ascending)`, camera cells ascending.
    pub sets: Vec<(u32, &'a [u32])>,
    /// The most probes of this class one camera cell's set may hold.
    pub ceiling: usize,
    /// Per probe in record order, whether the fit may drop it from this
    /// class: never a probe the class must keep (authored water, or a probe
    /// binding water and world faces in the world class).
    pub droppable: &'a [bool],
    /// Per probe in record order, its bound area: the smallest drops first.
    pub area: &'a [f64],
}

/// What the fit dropped from one class.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ClassDrops {
    /// Dropped probes, ascending.
    pub dropped: Vec<u32>,
    /// The camera cell with the largest pre-drop set and its size, the
    /// lowest cell on a tie; `None` when no cell passed the ceiling.
    pub worst: Option<(u32, usize)>,
}

/// A camera cell the fit cannot bring under the ceiling: the probes it must
/// keep alone pass it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Overfull {
    pub camera_cell: u32,
    /// The kept-by-rule probes in its set, ascending.
    pub held: Vec<u32>,
}

/// Drop droppable probes until every set fits `sets.ceiling`. Each step
/// drops, among the droppable probes still in an over-full cell's set, the
/// one of smallest bound area. A tie is an area within the placement tie
/// tolerance of that step's smallest, never a chain of areas each within it
/// of the next; among tied probes the later in record order drops, so the
/// earlier (fluid entity, then face order) keeps its slot. That is the fit's
/// own tie rule (AC 1); on such a chain it can keep other probes than the
/// level-wide cap would. Only the cells holding a dropped probe change. A
/// cell whose kept-by-rule probes alone pass the ceiling refuses, the lowest
/// such cell first. Sequential and over a total order: independent of worker
/// count.
pub(crate) fn drop_to_ceiling(sets: &ClassSets<'_>) -> Result<ClassDrops, Overfull> {
    let ceiling = sets.ceiling;
    for &(camera_cell, set) in &sets.sets {
        let held: Vec<u32> = set
            .iter()
            .copied()
            .filter(|&p| !sets.droppable[p as usize])
            .collect();
        if held.len() > ceiling {
            return Err(Overfull { camera_cell, held });
        }
    }
    let mut worst: Option<(u32, usize)> = None;
    for &(cell, set) in &sets.sets {
        if set.len() > ceiling && worst.is_none_or(|(_, size)| set.len() > size) {
            worst = Some((cell, set.len()));
        }
    }
    if worst.is_none() {
        return Ok(ClassDrops::default());
    }

    let probe_count = sets.droppable.len();
    let mut counts: Vec<usize> = sets.sets.iter().map(|(_, set)| set.len()).collect();
    let mut overfull = counts.iter().filter(|&&count| count > ceiling).count();
    // Per droppable probe: the sets holding it, and how many are over-full.
    let mut sets_of: Vec<Vec<u32>> = vec![Vec::new(); probe_count];
    let mut refs = vec![0usize; probe_count];
    for (index, (_, set)) in sets.sets.iter().enumerate() {
        for &probe in set.iter().filter(|&&p| sets.droppable[p as usize]) {
            sets_of[probe as usize].push(index as u32);
            if counts[index] > ceiling {
                refs[probe as usize] += 1;
            }
        }
    }
    // Candidates only ever leave (cells only empty), so one pass over them
    // in area order, then record order, finds each step's smallest.
    let mut order: Vec<u32> = (0..probe_count as u32)
        .filter(|&p| refs[p as usize] > 0)
        .collect();
    order.sort_by(|&a, &b| {
        sets.area[a as usize]
            .total_cmp(&sets.area[b as usize])
            .then(a.cmp(&b))
    });
    let mut dropped = vec![false; probe_count];
    let live =
        |p: u32, dropped: &[bool], refs: &[usize]| !dropped[p as usize] && refs[p as usize] > 0;
    let mut cursor = 0;
    let mut out = Vec::new();
    while overfull > 0 {
        while !live(order[cursor], &dropped, &refs) {
            cursor += 1;
        }
        let smallest = sets.area[order[cursor] as usize];
        let pick = order[cursor..]
            .iter()
            .copied()
            .take_while(|&p| tied(sets.area[p as usize], smallest))
            .filter(|&p| live(p, &dropped, &refs))
            .max()
            .expect("the cursor's probe is live and tied with itself");
        dropped[pick as usize] = true;
        out.push(pick);
        for &index in &sets_of[pick as usize] {
            let index = index as usize;
            counts[index] -= 1;
            if counts[index] == ceiling {
                overfull -= 1;
                for &probe in sets.sets[index].1 {
                    if sets.droppable[probe as usize] {
                        refs[probe as usize] -= 1;
                    }
                }
            }
        }
    }
    out.sort_unstable();
    Ok(ClassDrops {
        dropped: out,
        worst,
    })
}

#[cfg(test)]
#[path = "drops_tests.rs"]
mod tests;
