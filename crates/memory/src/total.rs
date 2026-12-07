// Totals: every figure names its source and scope, and absence is a reason, never zero.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

/// Where a total came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The ledger's requested bytes. Never driver memory.
    Ledger,
    /// `Device::generate_allocator_report` (DX12 and Vulkan).
    AllocatorReport,
    /// The Metal device's `currentAllocatedSize`.
    MetalDevice,
    /// An outside sample of the process, naming its measure (RSS, footprint,
    /// working set, private bytes).
    OsProcess { measure: String },
}

/// How much a total covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extent {
    Process,
    Device,
    SystemWide,
}

/// Whether the measured engine ran with debug assertions. Host figures from
/// such a build are not a release engine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildProfile {
    DebugAssertions,
    NoDebugAssertions,
}

impl BuildProfile {
    /// The profile this crate was compiled under, which is the engine's own
    /// in every workspace build profile.
    pub const fn current() -> BuildProfile {
        if cfg!(debug_assertions) {
            BuildProfile::DebugAssertions
        } else {
            BuildProfile::NoDebugAssertions
        }
    }
}

/// A total's scope: its extent, the backend (device totals) or OS (process
/// totals) it was read on, and the engine's build profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub extent: Extent,
    pub platform: String,
    pub build_profile: BuildProfile,
}

/// A total's value: signed bytes, since a difference may be negative and is
/// reported as such, or unavailable with its reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Amount {
    Bytes(i64),
    Unavailable { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Total {
    pub source: Source,
    pub scope: Scope,
    pub amount: Amount,
}

impl Total {
    pub fn bytes(source: Source, scope: Scope, bytes: i64) -> Total {
        Total {
            source,
            scope,
            amount: Amount::Bytes(bytes),
        }
    }

    /// A total the source could not give here, with the reason it could not.
    pub fn unavailable(source: Source, scope: Scope, reason: impl Into<String>) -> Total {
        Total {
            source,
            scope,
            amount: Amount::Unavailable {
                reason: reason.into(),
            },
        }
    }

    /// The byte value, or `None` when unavailable. Absence never reads as 0.
    pub fn bytes_value(&self) -> Option<i64> {
        match self.amount {
            Amount::Bytes(bytes) => Some(bytes),
            Amount::Unavailable { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device_scope() -> Scope {
        Scope {
            extent: Extent::Device,
            platform: "metal".into(),
            build_profile: BuildProfile::NoDebugAssertions,
        }
    }

    #[test]
    fn unavailable_total_keeps_source_scope_and_reason_and_has_no_bytes() {
        let total = Total::unavailable(
            Source::MetalDevice,
            device_scope(),
            "needs the dev-tools feature",
        );
        assert_eq!(total.source, Source::MetalDevice);
        assert_eq!(total.scope, device_scope());
        assert_eq!(total.bytes_value(), None);
        assert_eq!(
            total.amount,
            Amount::Unavailable {
                reason: "needs the dev-tools feature".into(),
            }
        );
    }

    #[test]
    fn byte_total_keeps_a_negative_value() {
        let total = Total::bytes(Source::AllocatorReport, device_scope(), -4096);
        assert_eq!(total.bytes_value(), Some(-4096));
    }

    #[test]
    fn current_profile_follows_debug_assertions() {
        assert_eq!(
            BuildProfile::current() == BuildProfile::DebugAssertions,
            cfg!(debug_assertions)
        );
    }
}
