// Re-partition naming: which source brushes changed since the baseline build, so the Build
// Summary names a face an edit re-cut apart from a brush the author edited.
// See: context/lib/build_pipeline.md §Progress reporting, controls, and logging
//
// A face whose geometry changed counts against its source brush. When that brush's content
// is what the baseline build held, the face changed only because an edit moved a BSP split
// across it: a re-cut, named as a re-partition. The baseline's brushes come from a small
// map-scoped record, `"brush_sources"`, of every world brush's content digest: each build
// reads the nearest one before its lighting stages and files its own only once it succeeds.
// A missing or corrupt record names every changed face's brush as edited, as a build with
// no record would.

use std::collections::HashSet;

use crate::cache::{CacheKey, EntryIdentity, StageCache};
use crate::geometry::SourceSideDigest;
use crate::map_data::{MapData, TextureProjection};

/// The record's stage id. It reads no tracer, so it files under epoch 0.
pub(crate) const BRUSH_SOURCES_STAGE: &str = "brush_sources";
/// Version of the record and of the digest it holds. 2: the editor group
/// folds its sync-stable address, not its raw id.
pub(crate) const BRUSH_SOURCES_VERSION: u32 = 2;

const RECORD_MAGIC: &[u8; 4] = b"PRB1";

/// Per world brush (`MapData::brush_volumes` order), whether the baseline
/// build lacked it: new, or edited in geometry, texture, projection, an
/// owning entity's brush-affecting key, its editor group or its capture
/// override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BrushEdits {
    edited: Vec<bool>,
}

impl BrushEdits {
    /// Whether brush `brush` changed since the baseline. A brush index the
    /// table does not hold reads as edited.
    pub(crate) fn edited(&self, brush: u32) -> bool {
        self.edited.get(brush as usize).copied().unwrap_or(true)
    }
}

/// Each world brush's content digest, in brush order: its sides as a set
/// (each side's polygon in canonical corner order, as stable identity reads
/// it, with its texture and projection), its owning entity's digest, its
/// editor group (its sync-stable address and link id) and its capture
/// override. Side order, plane-point order, brush order and a linked-group
/// sync's renumbering of nested groups move none of it.
pub(crate) fn brush_digests(map: &MapData) -> Vec<u128> {
    map.brush_volumes
        .iter()
        .enumerate()
        .map(|(index, brush)| {
            let mut sides: Vec<[u8; 32]> = brush
                .sides
                .iter()
                .map(|side| {
                    let mut hasher = blake3::Hasher::new();
                    hasher.update(b"postretro brush side content v1\0");
                    hasher.update(&SourceSideDigest::of_polygon(&side.vertices).0.to_le_bytes());
                    fold_text(&mut hasher, &side.texture);
                    fold_projection(&mut hasher, &side.tex_projection);
                    *hasher.finalize().as_bytes()
                })
                .collect();
            sides.sort_unstable();
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"postretro brush content v1\0");
            hasher.update(&(sides.len() as u64).to_le_bytes());
            for side in &sides {
                hasher.update(side);
            }
            let owner = map.brush_owner_digests.get(index).copied().unwrap_or(0);
            hasher.update(&owner.to_le_bytes());
            match map
                .brush_assembly
                .get(index)
                .copied()
                .flatten()
                .and_then(|assembly| map.assemblies.get(assembly))
            {
                Some(assembly) => {
                    // The sync-stable address, never the raw group id: a
                    // linked-group sync renumbers groups nested in an
                    // instance without regrouping anything.
                    hasher.update(&[1]);
                    hasher.update(&(assembly.address.len() as u64).to_le_bytes());
                    for part in &assembly.address {
                        fold_text(&mut hasher, part);
                    }
                    fold_text(
                        &mut hasher,
                        assembly.linked_group_id.as_deref().unwrap_or(""),
                    );
                }
                None => {
                    hasher.update(&[0]);
                }
            }
            let capture = map
                .brush_capture_override
                .get(index)
                .copied()
                .unwrap_or_default();
            hasher.update(format!("{capture:?}").as_bytes());
            u128::from_le_bytes(
                hasher.finalize().as_bytes()[..16]
                    .try_into()
                    .expect("sixteen bytes"),
            )
        })
        .collect()
}

fn fold_text(hasher: &mut blake3::Hasher, text: &str) {
    hasher.update(&(text.len() as u64).to_le_bytes());
    hasher.update(text.as_bytes());
}

fn fold_projection(hasher: &mut blake3::Hasher, projection: &TextureProjection) {
    let words: Vec<f64> = match *projection {
        TextureProjection::Standard {
            u_offset,
            v_offset,
            angle,
            scale_u,
            scale_v,
        } => vec![0.0, u_offset, v_offset, angle, scale_u, scale_v],
        TextureProjection::Valve {
            u_axis,
            u_offset,
            v_axis,
            v_offset,
            scale_u,
            scale_v,
        } => vec![
            1.0, u_axis.x, u_axis.y, u_axis.z, u_offset, v_axis.x, v_axis.y, v_axis.z, v_offset,
            scale_u, scale_v,
        ],
    };
    for word in words {
        hasher.update(&word.to_bits().to_le_bytes());
    }
}

/// The record's payload: the digests sorted.
fn encode(digests: &[u128]) -> Vec<u8> {
    let mut sorted = digests.to_vec();
    sorted.sort_unstable();
    let mut bytes = Vec::with_capacity(8 + 16 * sorted.len());
    bytes.extend_from_slice(RECORD_MAGIC);
    bytes.extend_from_slice(&(sorted.len() as u32).to_le_bytes());
    for digest in sorted {
        bytes.extend_from_slice(&digest.to_le_bytes());
    }
    bytes
}

fn decode(bytes: Vec<u8>) -> Option<HashSet<u128>> {
    let rest = bytes.strip_prefix(RECORD_MAGIC)?;
    let (count, digests) = rest.split_at_checked(4)?;
    let count = u32::from_le_bytes(count.try_into().ok()?) as usize;
    let (chunks, tail) = digests.as_chunks::<16>();
    (chunks.len() == count && tail.is_empty())
        .then(|| chunks.iter().map(|c| u128::from_le_bytes(*c)).collect())
}

/// This build's brush record and what the nearest earlier one tells the cost
/// lines.
pub(crate) struct BrushSources {
    edits: Option<BrushEdits>,
    record: Option<PendingRecord>,
}

/// A record read against its baseline and not yet filed.
struct PendingRecord {
    key: CacheKey,
    identity: EntryIdentity,
    payload: Vec<u8>,
}

impl BrushSources {
    /// Which of the map's world brushes the nearest earlier build lacked.
    /// `None` without a cache, or when no earlier record serves: every
    /// changed face's brush then reads as edited.
    pub(crate) fn edits(&self) -> Option<&BrushEdits> {
        self.edits.as_ref()
    }

    /// File this build's record as the nearest for the next build. Called
    /// once the build succeeds, so a failed or cancelled build leaves the
    /// earlier record nearest and the next build names its edits against
    /// that.
    pub(crate) fn file(&self, cache: &StageCache) {
        let Some(record) = &self.record else {
            return;
        };
        // A record, not a bake: it logs no `[cache]` line of its own.
        if !cache.mark_used_identified(&record.key, &record.identity) {
            cache.put_identified(&record.key, &record.identity, &record.payload);
        }
    }
}

/// Read the nearest earlier build's record of this map and diff `map`'s
/// world brushes against it, keeping this build's record for
/// [`BrushSources::file`].
pub(crate) fn brush_sources(cache: Option<&StageCache>, map: &MapData) -> BrushSources {
    let Some(cache) = cache else {
        return BrushSources {
            edits: None,
            record: None,
        };
    };
    let identity = EntryIdentity::new(
        BRUSH_SOURCES_STAGE,
        BRUSH_SOURCES_VERSION,
        0,
        cache.map_identity(),
    );
    let baseline = cache.find_baseline(&identity, decode);
    let digests = brush_digests(map);
    let payload = encode(&digests);
    let key = CacheKey::new(BRUSH_SOURCES_STAGE, BRUSH_SOURCES_VERSION, &payload);
    let edits = baseline.map(|baseline| BrushEdits {
        edited: digests
            .iter()
            .map(|digest| !baseline.value.contains(digest))
            .collect(),
    });
    BrushSources {
        edits,
        record: Some(PendingRecord {
            key,
            identity,
            payload,
        }),
    }
}

#[cfg(test)]
mod tests;
