//! Target classes and the directive a target carries: which classes are
//! mandatory, which yield to pressure, and how two sources for one cluster
//! merge.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use crate::streaming::drain_budget::DrainClass;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TargetClass {
    Visible,
    Pinned,
    /// In the level's id-51 reach within lead L: mandatory, protected from eviction.
    Lead,
    /// Drawn for the planar mirror alone while the level's pools are at a seam
    /// window's size: optional, and ahead of every class that serves no pixel.
    Mirror,
    SeamWarm,
    /// In the reach past L, up to the baked maximum: optional.
    Band,
    Hysteresis,
    /// Drawn on a held frame with no other class: resident or on its way. A
    /// target, so no departure takes it, but optional, and the last capacity
    /// victim. Declared last, so every other class outranks it.
    Held,
}

impl TargetClass {
    pub(super) const fn is_pressure_eligible(self) -> bool {
        matches!(self, Self::SeamWarm | Self::Band)
    }

    /// The optional tier: what yields to mandatory work at real capacity.
    /// Hysteresis goes last, because it is what stops doorway thrash.
    pub(super) const fn is_optional(self) -> bool {
        !self.is_mandatory()
    }

    /// The mandatory tier: protected from eviction, read before optional work.
    pub(super) const fn is_mandatory(self) -> bool {
        matches!(self, Self::Visible | Self::Pinned | Self::Lead)
    }

    /// In the set a level entry waits on before its first frame: the
    /// mandatory tier.
    pub(super) const fn is_settle_target(self) -> bool {
        self.is_mandatory()
    }

    /// The class on the shared drain scale. Order-preserving, so the shared
    /// drain admits SH clusters in SH's own class order.
    pub(super) const fn drain_class(self) -> DrainClass {
        match self {
            Self::Visible => DrainClass::Visible,
            Self::Pinned => DrainClass::Pinned,
            Self::Lead => DrainClass::Lead,
            Self::Mirror => DrainClass::Mirror,
            Self::SeamWarm => DrainClass::SeamWarm,
            Self::Band => DrainClass::Prefetch,
            Self::Hysteresis | Self::Held => DrainClass::Hysteresis,
        }
    }
}

/// A target's class and priority. Priority only belongs to cold optional
/// work; protected classes intentionally carry zero
/// so authored policy cannot reorder visible, pinned, or retained work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TargetDirective {
    pub(super) class: TargetClass,
    pub(super) effective_priority: u32,
}

impl TargetDirective {
    pub(super) const fn new(class: TargetClass, authored_priority: u32) -> Self {
        Self {
            class,
            effective_priority: if class.is_pressure_eligible() {
                authored_priority
            } else {
                0
            },
        }
    }

    pub(super) fn supersedes(self, current: Self) -> bool {
        self.class < current.class
            || (self.class == current.class
                && self.class.is_pressure_eligible()
                && self.effective_priority > current.effective_priority)
    }
}
