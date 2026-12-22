// One class's slots, its flat level-id → slot map, and what placing and landing an install or eviction batch changes in each.
// See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency) · context/lib/resource_management.md §5.3

use bytemuck::{Pod, Zeroable};

use super::fade::ProbeInstallMode;
use crate::fluid_surface::reflection::FLUID_REFLECTION_NO_PROBE;

/// A map entry's resident flag. The rest of the word is the slot.
pub const PROBE_SLOT_RESIDENT: u32 = 1 << 31;
/// A map entry's slot bits.
pub const PROBE_SLOT_MASK: u32 = !PROBE_SLOT_RESIDENT;
/// The slot word of a probe no slot holds. Zero, so a freshly created map
/// reads every probe non-resident.
pub const PROBE_SLOT_NON_RESIDENT: u32 = 0;

/// One level probe's map entry, as `reflection_probe_slot.wgsl`'s
/// `ReflectionProbeSlotEntry` reads it: its slot word and the scene-clock
/// time its install fade starts from. One write sets both, so an install's
/// fade start lands in the very submission that makes it readable.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct ProbeSlotEntry {
    /// `PROBE_SLOT_RESIDENT | slot`, or [`PROBE_SLOT_NON_RESIDENT`].
    pub slot: u32,
    /// The install time (`ProbeInstallMode::install_time`); 0 while not
    /// resident, where no reader reads it.
    pub installed: f32,
}

/// Bytes of one map entry.
pub const PROBE_SLOT_ENTRY_BYTES: usize = 8;
const _: () = assert!(std::mem::size_of::<ProbeSlotEntry>() == PROBE_SLOT_ENTRY_BYTES);

impl ProbeSlotEntry {
    /// The entry of a probe no slot holds: all zero, as a fresh map reads.
    pub const NON_RESIDENT: Self = Self {
        slot: PROBE_SLOT_NON_RESIDENT,
        installed: 0.0,
    };

    /// The entry naming `slot` resident, its fade starting at `installed`.
    pub fn resident(slot: u32, installed: f32) -> Self {
        Self {
            slot: probe_slot_entry(slot),
            installed,
        }
    }
}

/// The slot word naming `slot` resident.
pub fn probe_slot_entry(slot: u32) -> u32 {
    debug_assert_eq!(
        slot & PROBE_SLOT_RESIDENT,
        0,
        "slot {slot} overflows the entry"
    );
    PROBE_SLOT_RESIDENT | slot
}

/// The slot a reader draws level probe `probe` from: its map entry's slot
/// while resident, else [`FLUID_REFLECTION_NO_PROBE`], which drops the whole
/// reflection stack exactly as a face bound to no probe does. The no-probe id
/// and any id past the map resolve to no probe. `map` is a flat table keyed
/// by level probe id, read from a face's binding, never a position. Mirrors
/// `reflection_probe_slot.wgsl`'s `reflection_probe_slot`.
pub fn resolve_probe_slot(map: &[ProbeSlotEntry], probe: u32) -> u32 {
    match map.get(probe as usize) {
        Some(entry) if entry.slot & PROBE_SLOT_RESIDENT != 0 => entry.slot & PROBE_SLOT_MASK,
        _ => FLUID_REFLECTION_NO_PROBE,
    }
}

/// One GPU write an eviction or install makes, in the order the pool's writes
/// must reach the GPU. A submission boundary may fall between any two, and a
/// frame may read the state any prefix leaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProbePoolWrite {
    /// An eviction: clear `probe`'s map entry, before any write reuses its
    /// slot.
    ClearEntry { probe: u32 },
    /// An eviction: mark `slot`'s table row free, so the sums pass skips it.
    FreeRow { slot: u32 },
    /// An install: `probe`'s whole tile record into `slot`.
    Tiles { probe: u32, slot: u32 },
    /// An install: `probe`'s table row at `slot`.
    Row { probe: u32, slot: u32 },
    /// An install: `probe`'s map entry naming `slot`, with its install time,
    /// after its tiles and row.
    SetEntry { probe: u32, entry: ProbeSlotEntry },
}

/// One batch's writes, and the installs no free slot took.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProbePoolBatch {
    pub writes: Vec<ProbePoolWrite>,
    pub refused: Vec<u32>,
}

/// A probe that gave up its slot: its entry clear and row free wait for the
/// drain that lands them ([`ProbeSlotMap::land_eviction`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeEviction {
    pub probe: u32,
    pub slot: u32,
}

/// A probe given a slot, its tiles and row still to land there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbePlacement {
    pub probe: u32,
    pub slot: u32,
    /// Numbers this placement alone: a later one, of the same probe into the
    /// same slot too, takes another number.
    pub serial: u64,
}

/// What one batch gives up and takes, nothing of it landed, and the installs
/// no free slot took. Every eviction lands before any placement.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProbePlacements {
    pub evictions: Vec<ProbeEviction>,
    pub placed: Vec<ProbePlacement>,
    pub refused: Vec<u32>,
}

/// One class's pool: which level probe each slot is given to, and each level
/// probe's map entry. Slots are storage: a slot has no position, and an
/// install takes the lowest free slot, whatever the probe or the camera.
///
/// The two move apart when installs stream: [`Self::place`] gives and takes
/// slots at once, and an entry changes only where its batch lands. Batches
/// land in the order they were placed.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeSlotMap {
    /// Per slot, the placement it is given to.
    holders: Vec<Option<ProbePlacement>>,
    /// Per level probe, the slot it is given, landed or not.
    given: Vec<Option<u32>>,
    /// Per level probe, its map entry once every landed write is in.
    entries: Vec<ProbeSlotEntry>,
    /// Placements so far.
    placements: u64,
}

impl ProbeSlotMap {
    /// `slot_count` free slots over a level of `probe_count` probes, every
    /// entry non-resident.
    pub fn new(probe_count: usize, slot_count: usize) -> Self {
        Self {
            holders: vec![None; slot_count],
            given: vec![None; probe_count],
            entries: vec![ProbeSlotEntry::NON_RESIDENT; probe_count],
            placements: 0,
        }
    }

    pub fn slot_count(&self) -> usize {
        self.holders.len()
    }

    /// The map, one entry per level probe, as the GPU holds it once every
    /// landed write is in.
    pub fn entries(&self) -> &[ProbeSlotEntry] {
        &self.entries
    }

    /// The slot readers draw `probe` from, while its entry names one.
    pub fn slot_of(&self, probe: u32) -> Option<u32> {
        let entry = self.entries.get(probe as usize)?.slot;
        (entry & PROBE_SLOT_RESIDENT != 0).then_some(entry & PROBE_SLOT_MASK)
    }

    /// The slot `probe` is given, landed or not, if any.
    pub fn given_slot(&self, probe: u32) -> Option<u32> {
        self.given.get(probe as usize).copied().flatten()
    }

    /// The probe `slot` is given to, landed or not, if any.
    pub fn holder(&self, slot: u32) -> Option<u32> {
        let holder = self.holders.get(slot as usize).copied().flatten()?;
        Some(holder.probe)
    }

    /// Slots whose probe readers can draw: given, and its entry landed.
    pub fn resident(&self) -> usize {
        self.holders
            .iter()
            .flatten()
            .filter(|holder| self.slot_of(holder.probe) == Some(holder.slot))
            .count()
    }

    /// Take back the slot of each probe of `evict` that has one, then give
    /// each probe of `install` without one the lowest free slot. Changes no
    /// entry: land each eviction and then each placement, in the order of the
    /// batches that made them.
    ///
    /// An install moves its probe's whole record at once. A probe already
    /// given a slot, or past the level, takes none; an install with no free
    /// slot is refused.
    pub fn place(&mut self, evict: &[u32], install: &[u32]) -> ProbePlacements {
        let mut batch = ProbePlacements::default();
        for &probe in evict {
            let Some(slot) = self.given.get_mut(probe as usize).and_then(Option::take) else {
                continue;
            };
            self.holders[slot as usize] = None;
            batch.evictions.push(ProbeEviction { probe, slot });
        }
        for &probe in install {
            if self.given.get(probe as usize) != Some(&None) {
                continue;
            }
            let Some(slot) = self.holders.iter().position(Option::is_none) else {
                batch.refused.push(probe);
                continue;
            };
            self.placements += 1;
            let placement = ProbePlacement {
                probe,
                slot: slot as u32,
                serial: self.placements,
            };
            self.holders[slot] = Some(placement);
            self.given[probe as usize] = Some(placement.slot);
            batch.placed.push(placement);
        }
        batch
    }

    /// `eviction`'s turn to land: its entry clears and its row reads free. It
    /// lands behind the batch that installed the probe, and ahead of any that
    /// reuses its slot or installs the probe again.
    pub fn land_eviction(&mut self, eviction: ProbeEviction) -> [ProbePoolWrite; 2] {
        let ProbeEviction { probe, slot } = eviction;
        self.entries[probe as usize] = ProbeSlotEntry::NON_RESIDENT;
        [
            ProbePoolWrite::ClearEntry { probe },
            ProbePoolWrite::FreeRow { slot },
        ]
    }

    /// `placement`'s tiles and row have landed: the entry that shows it, its
    /// fade starting at `mode`'s install time. In play the probe's whole
    /// reflection stack fades in from 0 on the frame at that time, restarting
    /// on every reinstall; a settled install draws at full weight. `None`, and
    /// no entry, for a probe that left its slot since it was placed, whoever
    /// holds that slot now.
    pub fn land_placement(
        &mut self,
        placement: ProbePlacement,
        mode: ProbeInstallMode,
    ) -> Option<ProbePoolWrite> {
        let ProbePlacement { probe, slot, .. } = placement;
        if self.holders[slot as usize] != Some(placement) {
            return None;
        }
        let entry = ProbeSlotEntry::resident(slot, mode.install_time());
        self.entries[probe as usize] = entry;
        Some(ProbePoolWrite::SetEntry { probe, entry })
    }

    /// [`Self::place`] and land at once: an all-resident load, whose writes
    /// all go in one sequence.
    ///
    /// Ordering: every eviction's entry clear precedes every install's
    /// writes, so no slot is reused while an entry still names it; an
    /// install's entry is set after its tiles and row, so it lands in their
    /// submission or a later one.
    pub fn plan(
        &mut self,
        evict: &[u32],
        install: &[u32],
        mode: ProbeInstallMode,
    ) -> ProbePoolBatch {
        let ProbePlacements {
            evictions,
            placed,
            refused,
        } = self.place(evict, install);
        let mut writes = Vec::with_capacity(evictions.len() * 2 + placed.len() * 3);
        for eviction in evictions {
            writes.extend(self.land_eviction(eviction));
        }
        for placement in placed {
            let ProbePlacement { probe, slot, .. } = placement;
            writes.push(ProbePoolWrite::Tiles { probe, slot });
            writes.push(ProbePoolWrite::Row { probe, slot });
            writes.extend(self.land_placement(placement, mode));
        }
        ProbePoolBatch { writes, refused }
    }
}
