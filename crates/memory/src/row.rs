// Ledger row model: families, lifetimes, resource kinds and one resource's row.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::fmt;

/// Who a resource's bytes belong to. `Unclaimed` holds everything created
/// outside any family scope; `Swapchain` is a derived row no creation
/// records.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    WorldGeometry,
    Materials,
    Lightmap,
    Sh,
    ReflectionProbes,
    Shadows,
    SceneTargets,
    Fog,
    Fluid,
    Models,
    Particles,
    Ui,
    Debug,
    FrameUniforms,
    Staging,
    QuerySets,
    Swapchain,
    Unclaimed,
}

impl Family {
    /// Every family, in report order.
    pub const ALL: [Family; 18] = [
        Family::WorldGeometry,
        Family::Materials,
        Family::Lightmap,
        Family::Sh,
        Family::ReflectionProbes,
        Family::Shadows,
        Family::SceneTargets,
        Family::Fog,
        Family::Fluid,
        Family::Models,
        Family::Particles,
        Family::Ui,
        Family::Debug,
        Family::FrameUniforms,
        Family::Staging,
        Family::QuerySets,
        Family::Swapchain,
        Family::Unclaimed,
    ];

    /// The family's report name.
    pub const fn name(self) -> &'static str {
        match self {
            Family::WorldGeometry => "world_geometry",
            Family::Materials => "materials",
            Family::Lightmap => "lightmap",
            Family::Sh => "sh",
            Family::ReflectionProbes => "reflection_probes",
            Family::Shadows => "shadows",
            Family::SceneTargets => "scene_targets",
            Family::Fog => "fog",
            Family::Fluid => "fluid",
            Family::Models => "models",
            Family::Particles => "particles",
            Family::Ui => "ui",
            Family::Debug => "debug",
            Family::FrameUniforms => "frame_uniforms",
            Family::Staging => "staging",
            Family::QuerySets => "query_sets",
            Family::Swapchain => "swapchain",
            Family::Unclaimed => "unclaimed",
        }
    }
}

impl fmt::Display for Family {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How long a resource is meant to live: for the device, for one level set
/// (by its load generation), or retiring after a pool growth or an unload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lifetime {
    Device,
    LevelSet(u64),
    Retiring,
}

impl fmt::Display for Lifetime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Lifetime::Device => f.write_str("device"),
            Lifetime::LevelSet(generation) => write!(f, "level_set({generation})"),
            Lifetime::Retiring => f.write_str("retiring"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ResourceKind {
    Buffer,
    Texture,
    QuerySet,
}

impl ResourceKind {
    pub const fn name(self) -> &'static str {
        match self {
            ResourceKind::Buffer => "buffer",
            ResourceKind::Texture => "texture",
            ResourceKind::QuerySet => "query_set",
        }
    }
}

/// A family and lifetime a creation is charged to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Claim {
    pub family: Family,
    pub lifetime: Lifetime,
}

impl Claim {
    /// Where a creation outside every scope lands. Its lifetime is unknown;
    /// `device` is the conservative reading.
    pub const UNCLAIMED: Claim = Claim {
        family: Family::Unclaimed,
        lifetime: Lifetime::Device,
    };
}

/// What a creation asks the ledger to record.
#[derive(Clone, Copy, Debug)]
pub struct Allocation<'a> {
    pub kind: ResourceKind,
    /// Requested bytes, never driver memory.
    pub bytes: u64,
    /// The byte count rests on a stated assumption (an unsized depth format,
    /// say), not on the format's own size.
    pub bytes_assumed: bool,
    pub label: Option<&'a str>,
}

/// One resource's row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub family: Family,
    pub lifetime: Lifetime,
    pub kind: ResourceKind,
    pub bytes: u64,
    pub bytes_assumed: bool,
    pub label: Option<Box<str>>,
}

impl Row {
    pub fn new(claim: Claim, allocation: Allocation<'_>) -> Row {
        Row {
            family: claim.family,
            lifetime: claim.lifetime,
            kind: allocation.kind,
            bytes: allocation.bytes,
            bytes_assumed: allocation.bytes_assumed,
            label: allocation.label.map(Box::from),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Drift guard: `ALL` lists every variant once, in declaration order, and
    // names are unique.
    #[test]
    fn family_all_lists_every_family_once_with_unique_names() {
        fn ordinal(family: Family) -> usize {
            match family {
                Family::WorldGeometry => 0,
                Family::Materials => 1,
                Family::Lightmap => 2,
                Family::Sh => 3,
                Family::ReflectionProbes => 4,
                Family::Shadows => 5,
                Family::SceneTargets => 6,
                Family::Fog => 7,
                Family::Fluid => 8,
                Family::Models => 9,
                Family::Particles => 10,
                Family::Ui => 11,
                Family::Debug => 12,
                Family::FrameUniforms => 13,
                Family::Staging => 14,
                Family::QuerySets => 15,
                Family::Swapchain => 16,
                Family::Unclaimed => 17,
            }
        }
        for (index, family) in Family::ALL.iter().enumerate() {
            assert_eq!(ordinal(*family), index, "{family}");
        }
        let mut names: Vec<_> = Family::ALL.iter().map(|family| family.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Family::ALL.len());
    }

    #[test]
    fn lifetime_names_carry_the_level_generation() {
        assert_eq!(Lifetime::Device.to_string(), "device");
        assert_eq!(Lifetime::LevelSet(7).to_string(), "level_set(7)");
        assert_eq!(Lifetime::Retiring.to_string(), "retiring");
    }

    #[test]
    fn row_copies_claim_allocation_and_label() {
        let row = Row::new(
            Claim {
                family: Family::Sh,
                lifetime: Lifetime::LevelSet(2),
            },
            Allocation {
                kind: ResourceKind::Texture,
                bytes: 4096,
                bytes_assumed: true,
                label: Some("dense slots"),
            },
        );
        assert_eq!(row.family, Family::Sh);
        assert_eq!(row.lifetime, Lifetime::LevelSet(2));
        assert_eq!(row.kind, ResourceKind::Texture);
        assert_eq!(row.bytes, 4096);
        assert!(row.bytes_assumed);
        assert_eq!(row.label.as_deref(), Some("dense slots"));
    }
}
