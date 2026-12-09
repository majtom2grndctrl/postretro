// Reflection-probe filing: the geometry stamp and derived-input digest a probe's summary and entry were last filed under, kept by its ray key.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality: Reflection-probe locality)
//
// Key digests only, no lighting value: the identity and entry keys rebuild
// from them, so a later filing under other keys removes what it supersedes.

/// Filing magic, ahead of the two digests.
const MAGIC: &[u8; 4] = b"RPF1";

/// Where a probe's summary and entry were last filed: its identity key is
/// `H(R, stamp)` and its entry key `H(identity, derived)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Filing {
    pub(super) stamp: [u8; 32],
    pub(super) derived: [u8; 32],
}

impl Filing {
    pub(super) fn to_bytes(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(MAGIC.len() + 64);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&self.stamp);
        out.extend_from_slice(&self.derived);
        out
    }

    /// `None` for bytes no [`Self::to_bytes`] wrote.
    pub(super) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(MAGIC)?;
        let (stamp, rest) = rest.split_first_chunk::<32>()?;
        let derived: [u8; 32] = rest.try_into().ok()?;
        Some(Self {
            stamp: *stamp,
            derived,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filing_round_trips_at_68_bytes_and_refuses_what_it_never_wrote() {
        let filing = Filing {
            stamp: [3; 32],
            derived: [9; 32],
        };
        let bytes = filing.to_bytes();
        assert_eq!(bytes.len(), 68);
        assert_eq!(Filing::from_bytes(&bytes), Some(filing));
        assert_eq!(Filing::from_bytes(&bytes[..67]), None);
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(Filing::from_bytes(&longer), None);
        assert_eq!(Filing::from_bytes(b"RPS1"), None);
    }
}
