// One class's slots, its flat level-id → slot map, and the ordered writes one install or eviction batch issues.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency) · context/lib/resource_management.md §5.3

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

/// One GPU write a batch issues, in the order the renderer must issue them.
/// Every write is a queue write; a submission boundary may fall between any
/// two, and a frame may read the state any prefix leaves.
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

/// One class's pool: which level probe each slot holds and each level
/// probe's map entry. Slots are storage: a slot has no position, and an
/// install takes the lowest free slot, whatever the probe or the camera.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeSlotMap {
    /// Per slot, the level probe it holds.
    holders: Vec<Option<u32>>,
    /// Per level probe, its map entry once the batch's writes land.
    entries: Vec<ProbeSlotEntry>,
}

impl ProbeSlotMap {
    /// `slot_count` free slots over a level of `probe_count` probes, every
    /// entry non-resident.
    pub fn new(probe_count: usize, slot_count: usize) -> Self {
        Self {
            holders: vec![None; slot_count],
            entries: vec![ProbeSlotEntry::NON_RESIDENT; probe_count],
        }
    }

    pub fn slot_count(&self) -> usize {
        self.holders.len()
    }

    /// The map, one entry per level probe, as the GPU holds it once every
    /// planned write has landed.
    pub fn entries(&self) -> &[ProbeSlotEntry] {
        &self.entries
    }

    /// The slot holding `probe`, while resident.
    pub fn slot_of(&self, probe: u32) -> Option<u32> {
        let entry = self.entries.get(probe as usize)?.slot;
        (entry & PROBE_SLOT_RESIDENT != 0).then_some(entry & PROBE_SLOT_MASK)
    }

    /// The probe `slot` holds, if any.
    pub fn holder(&self, slot: u32) -> Option<u32> {
        self.holders.get(slot as usize).copied().flatten()
    }

    /// Resident probes.
    pub fn resident(&self) -> usize {
        self.holders.iter().flatten().count()
    }

    /// Plan one batch: evict each resident probe of `evict`, then install
    /// each non-resident probe of `install` into the lowest free slot, its
    /// entry recording `mode`'s install time: in play the probe's whole
    /// reflection stack fades in from 0 on the frame at that time, restarting
    /// on every reinstall; a settled install draws at full weight.
    ///
    /// Ordering: every eviction's entry clear precedes every install's
    /// writes, so no slot is reused while an entry still names it; an
    /// install's entry is set after its tiles and row, so it lands in their
    /// submission or a later one. An install moves its probe's whole record
    /// at once. A probe already resident, or past the level, installs
    /// nothing; an install with no free slot is refused.
    pub fn plan(
        &mut self,
        evict: &[u32],
        install: &[u32],
        mode: ProbeInstallMode,
    ) -> ProbePoolBatch {
        let installed = mode.install_time();
        let mut batch = ProbePoolBatch::default();
        for &probe in evict {
            let Some(slot) = self.slot_of(probe) else {
                continue;
            };
            self.entries[probe as usize] = ProbeSlotEntry::NON_RESIDENT;
            self.holders[slot as usize] = None;
            batch.writes.push(ProbePoolWrite::ClearEntry { probe });
            batch.writes.push(ProbePoolWrite::FreeRow { slot });
        }
        for &probe in install {
            if probe as usize >= self.entries.len() || self.slot_of(probe).is_some() {
                continue;
            }
            let Some(slot) = self.holders.iter().position(Option::is_none) else {
                batch.refused.push(probe);
                continue;
            };
            let slot = slot as u32;
            let entry = ProbeSlotEntry::resident(slot, installed);
            self.holders[slot as usize] = Some(probe);
            self.entries[probe as usize] = entry;
            batch.writes.push(ProbePoolWrite::Tiles { probe, slot });
            batch.writes.push(ProbePoolWrite::Row { probe, slot });
            batch.writes.push(ProbePoolWrite::SetEntry { probe, entry });
        }
        batch
    }
}
