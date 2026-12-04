// A light's directory entry: the reach geometry its partitions were baked against,
// its embedded-emitter flag, and which partition holds each chart under which frame.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use crate::geometry::{StableFaceId, StableTriangleId};
use crate::reach_geometry::TriangleBox;

/// One partition a directory lists: its entry key input and its charts.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DirectoryPartition {
    pub(crate) input: [u8; 32],
    pub(crate) charts: Vec<DirectoryChart>,
}

/// One chart a partition holds: its stable id and the frame its records were
/// walked in. A chart of the same id under another frame holds no record a
/// warm build can reuse, so the dense-change signal and the cost lines tell
/// it apart from a kept chart before any partition is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct DirectoryChart {
    pub(crate) id: StableFaceId,
    pub(crate) frame: u128,
}

/// What a warm miss diffs against: the reach geometry and flag the light's
/// partitions were baked under, and where each chart's records live.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LightDirectory {
    pub(crate) embedded: bool,
    /// Sorted by stable id; each box exact, unpadded.
    pub(crate) reach: Vec<TriangleBox>,
    /// Sorted by input.
    pub(crate) partitions: Vec<DirectoryPartition>,
}

/// The directory payload's layout. It folds into the directory's key and the
/// identity it is filed under, so a directory of another layout is neither
/// served nor found as a baseline.
///
/// 2: each listed chart carries its frame.
pub(crate) const DIRECTORY_FORMAT: u32 = 2;

/// Bytes per reach triangle: face geometry, variant, ordinal, box.
const TRIANGLE_BYTES: usize = 16 + 8 + 4 + 24;
/// Bytes per listed chart: id geometry, variant, frame.
const CHART_BYTES: usize = 16 + 8 + 16;

impl LightDirectory {
    pub(crate) fn encode(&self) -> Vec<u8> {
        let charts: usize = self.partitions.iter().map(|p| p.charts.len()).sum();
        let mut out = Vec::with_capacity(
            9 + TRIANGLE_BYTES * self.reach.len()
                + 36 * self.partitions.len()
                + CHART_BYTES * charts,
        );
        out.push(u8::from(self.embedded));
        out.extend_from_slice(&(self.reach.len() as u32).to_ne_bytes());
        for triangle in &self.reach {
            out.extend_from_slice(&triangle.id.face.geometry.to_ne_bytes());
            out.extend_from_slice(&triangle.id.face.variant.to_ne_bytes());
            out.extend_from_slice(&triangle.id.ordinal.to_ne_bytes());
            for c in triangle.min.into_iter().chain(triangle.max) {
                out.extend_from_slice(&c.to_ne_bytes());
            }
        }
        out.extend_from_slice(&(self.partitions.len() as u32).to_ne_bytes());
        for partition in &self.partitions {
            out.extend_from_slice(&partition.input);
            out.extend_from_slice(&(partition.charts.len() as u32).to_ne_bytes());
            for chart in &partition.charts {
                out.extend_from_slice(&chart.id.geometry.to_ne_bytes());
                out.extend_from_slice(&chart.id.variant.to_ne_bytes());
                out.extend_from_slice(&chart.frame.to_ne_bytes());
            }
        }
        out
    }

    /// `None` on any truncation, trailing bytes or a non-finite box.
    pub(crate) fn decode(bytes: &[u8]) -> Option<Self> {
        let mut at = bytes;
        let mut take = |len: usize| -> Option<&[u8]> {
            if at.len() < len {
                return None;
            }
            let (head, rest) = at.split_at(len);
            at = rest;
            Some(head)
        };
        let embedded = match take(1)?[0] {
            0 => false,
            1 => true,
            _ => return None,
        };
        let u32_of = |b: &[u8]| u32::from_ne_bytes(b.try_into().expect("4 bytes"));
        let triangles = u32_of(take(4)?) as usize;
        let mut reach = Vec::with_capacity(triangles.min(bytes.len() / TRIANGLE_BYTES));
        for _ in 0..triangles {
            let b = take(TRIANGLE_BYTES)?;
            let f = |i: usize| {
                f32::from_ne_bytes(b[28 + 4 * i..32 + 4 * i].try_into().expect("4 bytes"))
            };
            let (min, max) = ([f(0), f(1), f(2)], [f(3), f(4), f(5)]);
            if !min.iter().chain(&max).all(|c| c.is_finite()) {
                return None;
            }
            reach.push(TriangleBox {
                id: StableTriangleId {
                    face: StableFaceId {
                        geometry: u128::from_ne_bytes(b[..16].try_into().expect("16 bytes")),
                        variant: u64::from_ne_bytes(b[16..24].try_into().expect("8 bytes")),
                    },
                    ordinal: u32_of(&b[24..28]),
                },
                offset: u32::MAX,
                min,
                max,
            });
        }
        let count = u32_of(take(4)?) as usize;
        let mut partitions = Vec::with_capacity(count.min(bytes.len() / 36));
        for _ in 0..count {
            let input: [u8; 32] = take(32)?.try_into().expect("32 bytes");
            let charts = u32_of(take(4)?) as usize;
            let listed = take(charts.checked_mul(CHART_BYTES)?)?;
            partitions.push(DirectoryPartition {
                input,
                charts: listed
                    .as_chunks::<CHART_BYTES>()
                    .0
                    .iter()
                    .map(|b| DirectoryChart {
                        id: StableFaceId {
                            geometry: u128::from_ne_bytes(b[..16].try_into().expect("16 bytes")),
                            variant: u64::from_ne_bytes(b[16..24].try_into().expect("8 bytes")),
                        },
                        frame: u128::from_ne_bytes(b[24..].try_into().expect("16 bytes")),
                    })
                    .collect(),
            });
        }
        at.is_empty().then_some(Self {
            embedded,
            reach,
            partitions,
        })
    }
}
