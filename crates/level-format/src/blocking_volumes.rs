//! Blocking volumes (id 66): invisible brushes that stop players, NPCs or both.
//! See: context/lib/entity_model.md §7 · context/lib/build_pipeline.md §PRL section IDs

use crate::convex_leaf_codec::{SectionReader, brushes_byte_len, write_brushes, write_count};
use crate::environment_volumes::EnvironmentBrush;

pub const BLOCKING_VOLUMES_VERSION: u16 = 1;
/// Version and record count.
const HEADER_SIZE: usize = 2 + 4;
/// `blocks` and the brush count.
const MIN_RECORD_SIZE: usize = 1 + 4;

/// Which kinds of body a volume stops. Never empty: a volume that stopped
/// nobody would have no effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockedBodies(u8);

impl BlockedBodies {
    pub const PLAYERS: Self = Self(1 << 0);
    pub const NPCS: Self = Self(1 << 1);
    pub const EVERYONE: Self = Self(Self::PLAYERS.0 | Self::NPCS.0);

    /// `None` for a mask naming no kind, or one this version does not know.
    pub const fn from_bits(bits: u8) -> Option<Self> {
        if bits == 0 || bits & !Self::EVERYONE.0 != 0 {
            return None;
        }
        Some(Self(bits))
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub const fn stops_players(self) -> bool {
        self.0 & Self::PLAYERS.0 != 0
    }

    pub const fn stops_npcs(self) -> bool {
        self.0 & Self::NPCS.0 != 0
    }
}

/// One `blocking_volume` entity: the union of its convex brushes.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockingVolumeRecord {
    pub blocks: BlockedBodies,
    pub brushes: Vec<EnvironmentBrush>,
}

/// Little-endian u16 version, u32 record count. Each record: `blocks` u8 (bit 0
/// players, bit 1 NPCs), then the id-52 brush encoding. Written only when the
/// map has a volume, so a section holds at least one record.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockingVolumesSection {
    /// In map entity order.
    pub volumes: Vec<BlockingVolumeRecord>,
}

impl BlockingVolumesSection {
    pub fn byte_len(&self) -> usize {
        HEADER_SIZE
            + self
                .volumes
                .iter()
                .map(|volume| 1 + brushes_byte_len(&volume.brushes))
                .sum::<usize>()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.byte_len());
        self.write_to(&mut out)
            .expect("writing to a Vec cannot fail");
        out
    }

    /// Stream the wire bytes [`Self::to_bytes`] returns.
    pub fn write_to(&self, out: &mut (impl std::io::Write + ?Sized)) -> std::io::Result<()> {
        assert!(
            !self.volumes.is_empty(),
            "a map without blocking volumes writes no section"
        );
        out.write_all(&BLOCKING_VOLUMES_VERSION.to_le_bytes())?;
        write_count(out, self.volumes.len())?;
        for volume in &self.volumes {
            out.write_all(&[volume.blocks.bits()])?;
            write_brushes(out, &volume.brushes)?;
        }
        Ok(())
    }

    /// Every error names the fault, and the volume it is in.
    pub fn from_bytes(data: &[u8]) -> crate::Result<Self> {
        let mut r = SectionReader::new(data, "blocking volumes");
        let version = r.u16("version")?;
        if version != BLOCKING_VOLUMES_VERSION {
            return r.invalid(format!("unsupported version {version}"));
        }
        let count = r.bounded_count("record count", MIN_RECORD_SIZE)?;
        if count == 0 {
            return r.invalid("record count is 0; a map without volumes has no section".to_owned());
        }
        let mut volumes = Vec::with_capacity(count);
        for index in 0..count {
            let what = format!("volume {index}");
            let bits = r.u8(&format!("{what} blocks"))?;
            let Some(blocks) = BlockedBodies::from_bits(bits) else {
                return r.invalid(format!("{what} blocks mask {bits} is not 1, 2 or 3"));
            };
            volumes.push(BlockingVolumeRecord {
                blocks,
                brushes: r.brushes(&what)?,
            });
        }
        r.finish()?;
        Ok(Self { volumes })
    }
}

#[cfg(test)]
mod tests;
