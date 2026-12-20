//! Per-class probe demand from the cell-demand stage's cells through the
//! relation, and the one total admission order a pool fills by.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency)

use std::cmp::Reverse;

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_visibility::VisibleCells;

use super::tables::ProbeLevelTables;
use crate::streaming::drain_budget::DrainClass;

/// A demanded probe's tier in one class. Declaration order is precedence: a
/// probe several sources demand takes the first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ProbeTier {
    /// In a cell the main view draws.
    Visible,
    /// In a pinned cell.
    Pinned,
    /// In the camera cell's id-51 list within lead L.
    Lead,
    /// In the id-51 list past L, up to the baked maximum: optional.
    Band,
    /// Drawn on a frame that reads nothing new (off the portal path) and
    /// planned, with no other tier: kept, never read, the last optional
    /// capacity victim.
    Held,
}

impl ProbeTier {
    /// The tier settle waits on and capacity never evicts for a lower tier.
    pub(crate) const fn is_mandatory(self) -> bool {
        matches!(self, Self::Visible | Self::Pinned | Self::Lead)
    }

    /// The class on the shared drain scale; `None` for `Held`, which never
    /// reads.
    pub(crate) const fn drain_class(self) -> Option<DrainClass> {
        match self {
            Self::Visible => Some(DrainClass::Visible),
            Self::Pinned => Some(DrainClass::Pinned),
            Self::Lead => Some(DrainClass::Lead),
            Self::Band => Some(DrainClass::Prefetch),
            Self::Held => None,
        }
    }
}

/// What demand says of one probe in one class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Directive {
    pub(crate) tier: ProbeTier,
    /// Smallest id-51 lead of its cells from the camera cell, fixed point;
    /// `u32::MAX` outside the camera cell's list.
    pub(crate) lead: u32,
    /// Its band cells' id-49 priority; 0 outside the band.
    pub(crate) priority: u8,
    /// In the camera cell's fit set: its id-51 list at any lead, or a pin.
    pub(crate) in_fit: bool,
}

/// Capacity order key: the camera cell's mandatory fit-set probes, then
/// other mandatory (drawn) probes, then the band; within each, tier, higher
/// priority, nearer lead, then level probe id. Cell-graph facts only, and
/// total, so the admitted and refused sets never depend on read order.
pub(crate) type OrderKey = (u8, ProbeTier, Reverse<u8>, u32, u32);

impl Directive {
    pub(crate) fn order_key(&self, probe: u32) -> OrderKey {
        let rank = match (self.tier.is_mandatory(), self.in_fit) {
            (true, true) => 0,
            (true, false) => 1,
            (false, _) => 2,
        };
        (rank, self.tier, Reverse(self.priority), self.lead, probe)
    }
}

/// How this frame's drawn cells demand probes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DrawnDemand {
    /// Portal walk, or Settling and capture's full demand: drawn probes are
    /// `Visible` and read.
    Visible,
    /// Off the portal path in play: drawn planned probes are `Held`;
    /// nothing drawn reads.
    Held,
}

/// One recompute's inputs: the cell whose baked set is in force (also the
/// reflection-distance reference), lead L, and the main view's drawn cells.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DemandInputs<'a> {
    pub(crate) residency_set: &'a CellResidencySetSection,
    /// `None` before any camera cell with a baked set has been seen (a first
    /// frame in a solid or exterior cell): no baked set and no
    /// reflection-distance reference, so no world probe is demanded.
    pub(crate) baked_cell: Option<u32>,
    pub(crate) lead: u32,
    pub(crate) drawn: &'a VisibleCells,
    pub(crate) drawn_demand: DrawnDemand,
}

const NO_LEAD: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, Default)]
struct Facts {
    stamp: u32,
    baked_lead: u32,
    priority: u8,
    pinned: bool,
    drawn: bool,
}

/// Per-probe facts of one recompute, shared by both classes and reused
/// across recomputes, so a steady recompute allocates nothing.
#[derive(Debug, Default)]
pub(crate) struct DemandScratch {
    stamp: u32,
    facts: Vec<Facts>,
    touched: Vec<u32>,
}

impl DemandScratch {
    pub(crate) fn new(probe_count: usize) -> Self {
        Self {
            stamp: 0,
            facts: vec![Facts::default(); probe_count],
            touched: Vec::new(),
        }
    }

    fn touch(&mut self, probe: u32) -> &mut Facts {
        let facts = &mut self.facts[probe as usize];
        if facts.stamp != self.stamp {
            *facts = Facts {
                stamp: self.stamp,
                baked_lead: NO_LEAD,
                ..Facts::default()
            };
            self.touched.push(probe);
        }
        facts
    }

    /// Every probe the baked set, the pins or the drawn cells name.
    pub(crate) fn gather(&mut self, tables: &ProbeLevelTables, inputs: &DemandInputs<'_>) {
        self.stamp = self.stamp.wrapping_add(1).max(1);
        self.touched.clear();
        let baked_entries = match inputs.baked_cell {
            Some(cell) => inputs.residency_set.entries_for(cell as usize),
            None => &[],
        };
        for entry in baked_entries {
            let priority = tables.cell_priority(entry.cell_id);
            for &probe in tables.probes_in(entry.cell_id) {
                let facts = self.touch(probe);
                facts.baked_lead = facts.baked_lead.min(entry.lead);
                facts.priority = facts.priority.max(priority);
            }
        }
        for &cell in tables.pinned_cells() {
            for &probe in tables.probes_in(cell) {
                self.touch(probe).pinned = true;
            }
        }
        match inputs.drawn {
            VisibleCells::Culled(cells) => {
                for &cell in cells {
                    for &probe in tables.probes_in(cell) {
                        self.touch(probe).drawn = true;
                    }
                }
            }
            VisibleCells::DrawAll => {
                for probe in 0..tables.probe_count() as u32 {
                    self.touch(probe).drawn = true;
                }
            }
        }
    }
}

/// One class's demand as of the latest recompute.
#[derive(Debug, Default)]
pub(crate) struct ClassDemand {
    directive: Vec<Option<Directive>>,
    /// Admission position per probe; `u32::MAX` when not admitted.
    admitted_at: Vec<u32>,
    demanded: Vec<u32>,
    /// Every demanded non-`Held` probe in capacity order; the first
    /// `admitted` take the pool's slots.
    order: Vec<u32>,
    admitted: usize,
    /// Probes of the class in drawn cells, ascending; world probes only where
    /// they reflect from the camera cell.
    drawn: Vec<u32>,
    /// World probes in drawn cells the latest recompute left undemanded for
    /// want of a camera cell's bounds; an upper bound on those drawing
    /// unbound (the reflection-distance test needs the bounds). 0 for water
    /// and inside a cell.
    undemanded_without_cell: usize,
}

const NOT_ADMITTED: u32 = u32::MAX;

impl ClassDemand {
    pub(crate) fn new(probe_count: usize) -> Self {
        Self {
            directive: vec![None; probe_count],
            admitted_at: vec![NOT_ADMITTED; probe_count],
            ..Self::default()
        }
    }

    /// Rebuilds from `scratch`'s gathered facts. A world probe reflecting not
    /// from the baked cell, or with no baked cell, is never demanded, drawn or
    /// not: the reflection distance needs the camera cell's bounds, never the
    /// camera point. Drawn ones skipped for want of a cell are counted.
    /// `planned` is the class's planned probes, their batches landed or still
    /// out, read only to hold the drawn ones.
    pub(crate) fn rebuild(
        &mut self,
        tables: &ProbeLevelTables,
        class: ReflectionProbeClass,
        scratch: &DemandScratch,
        inputs: &DemandInputs<'_>,
        planned: &[bool],
    ) {
        for &probe in &self.demanded {
            self.directive[probe as usize] = None;
            self.admitted_at[probe as usize] = NOT_ADMITTED;
        }
        self.demanded.clear();
        self.order.clear();
        self.drawn.clear();
        self.undemanded_without_cell = 0;
        for &probe in &scratch.touched {
            if !tables.in_class(probe, class) {
                continue;
            }
            let facts = scratch.facts[probe as usize];
            if class == ReflectionProbeClass::World {
                let Some(cell) = inputs.baked_cell else {
                    self.undemanded_without_cell += usize::from(facts.drawn);
                    continue;
                };
                if !tables.reflects_from(probe, cell) {
                    continue;
                }
            }
            if facts.drawn {
                self.drawn.push(probe);
            }
            let baked = facts.baked_lead != NO_LEAD;
            let tier = if facts.drawn && inputs.drawn_demand == DrawnDemand::Visible {
                ProbeTier::Visible
            } else if facts.pinned {
                ProbeTier::Pinned
            } else if baked && facts.baked_lead <= inputs.lead {
                ProbeTier::Lead
            } else if baked {
                ProbeTier::Band
            } else if facts.drawn && planned[probe as usize] {
                ProbeTier::Held
            } else {
                continue;
            };
            self.directive[probe as usize] = Some(Directive {
                tier,
                lead: facts.baked_lead,
                priority: if tier == ProbeTier::Band {
                    facts.priority
                } else {
                    0
                },
                in_fit: facts.pinned || baked,
            });
            self.demanded.push(probe);
            if tier != ProbeTier::Held {
                self.order.push(probe);
            }
        }
        let directive = &self.directive;
        self.order.sort_unstable_by_key(|&probe| {
            directive[probe as usize]
                .expect("ordered probes are demanded")
                .order_key(probe)
        });
        self.drawn.sort_unstable();
    }

    /// Admits the first `slots` probes of the capacity order.
    pub(crate) fn admit(&mut self, slots: usize) {
        self.admitted = self.order.len().min(slots);
        for (at, &probe) in self.order[..self.admitted].iter().enumerate() {
            self.admitted_at[probe as usize] = at as u32;
        }
    }

    pub(crate) fn directive(&self, probe: u32) -> Option<Directive> {
        self.directive[probe as usize]
    }

    /// The probe's admission position, `None` when the pool's slots go to
    /// probes ahead of it in the capacity order.
    pub(crate) fn admitted_at(&self, probe: u32) -> Option<u32> {
        let at = self.admitted_at[probe as usize];
        (at != NOT_ADMITTED).then_some(at)
    }

    /// Admitted probes in capacity order.
    pub(crate) fn admitted(&self) -> &[u32] {
        &self.order[..self.admitted]
    }

    /// Mandatory probes the pool's slots do not reach, in capacity order:
    /// misses on purpose. On valid content every camera-cell fit-set probe
    /// is admitted, so only drawn probes outside the fit set land here.
    pub(crate) fn refused(&self) -> impl Iterator<Item = u32> + '_ {
        self.order[self.admitted..]
            .iter()
            .copied()
            .filter(|&probe| {
                self.directive[probe as usize]
                    .is_some_and(|directive| directive.tier.is_mandatory())
            })
    }

    /// Every demanded probe, `Held` included, in no fixed order.
    pub(crate) fn demanded(&self) -> &[u32] {
        &self.demanded
    }

    pub(crate) fn drawn(&self) -> &[u32] {
        &self.drawn
    }

    /// World probes in drawn cells left undemanded for want of a camera cell;
    /// an upper bound on those drawing unbound.
    pub(crate) fn undemanded_without_cell(&self) -> usize {
        self.undemanded_without_cell
    }
}
