// Totals: every figure names its source and scope, and absence is a reason, never zero.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use serde::{Deserialize, Serialize};

/// Where a total came from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Source {
    /// The ledger's requested bytes. Never driver memory.
    Ledger,
    /// `Device::generate_allocator_report`'s `total_allocated_bytes`: what
    /// wgpu's allocator handed out (DX12 and Vulkan).
    AllocatorAllocated,
    /// `Device::generate_allocator_report`'s `total_reserved_bytes`: the
    /// memory blocks behind those allocations, free room included.
    AllocatorReserved,
    /// The Metal device's `currentAllocatedSize`. Its scope is the
    /// `MTLDevice`, which every wgpu device this process opens on that GPU
    /// shares, so it counts their resources too. It also counts the
    /// swapchain's drawables, which Metal allocates through the device.
    MetalDevice,
    /// An outside sample of the process, naming its measure (RSS, footprint,
    /// working set, private bytes).
    OsProcess { measure: String },
    /// An independent total less the ledger total. `independent` names the
    /// total it was taken from; `None` when no independent total exists.
    Unattributed { independent: Option<Box<Source>> },
}

/// How much a total covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Extent {
    Process,
    Device,
    SystemWide,
}

/// Whether the measured engine ran with debug assertions. Host figures from
/// such a build are not a release engine's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    pub extent: Extent,
    pub platform: String,
    pub build_profile: BuildProfile,
}

/// A total's value: signed bytes, since a difference may be negative and is
/// reported as such, or unavailable with its reason.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Amount {
    Bytes(i64),
    Unavailable { reason: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

    /// A total of unsigned bytes, as allocators and devices report them.
    pub fn unsigned_bytes(source: Source, scope: Scope, bytes: u64) -> Total {
        Total::bytes(source, scope, signed(bytes))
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

/// Unsigned bytes as a total's signed value, saturating far past any device.
pub(crate) fn signed(bytes: u64) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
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
        let total = Total::bytes(Source::AllocatorAllocated, device_scope(), -4096);
        assert_eq!(total.bytes_value(), Some(-4096));
    }

    #[test]
    fn current_profile_follows_debug_assertions() {
        assert_eq!(
            BuildProfile::current() == BuildProfile::DebugAssertions,
            cfg!(debug_assertions)
        );
    }

    #[test]
    fn a_total_round_trips_through_json_with_its_source_and_scope() {
        let total = Total::bytes(
            Source::Unattributed {
                independent: Some(Box::new(Source::AllocatorAllocated)),
            },
            device_scope(),
            -12,
        );
        let json = serde_json::to_string(&total).unwrap();
        assert!(json.contains("\"kind\":\"unattributed\""), "{json}");
        assert!(json.contains("allocator_allocated"), "{json}");
        assert!(json.contains("\"platform\":\"metal\""), "{json}");
        let back: Total = serde_json::from_str(&json).unwrap();
        assert_eq!(back, total);
    }
}
