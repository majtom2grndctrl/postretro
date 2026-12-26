// Checked skies baked to a section, or served from the stage cache by their values and their images' bytes.
// See: context/lib/build_pipeline.md §Build Cache · resource_management.md §4.9

use std::io::{self, Write};
use std::path::PathBuf;

use postretro_level_format::coded_plane::{BlockCodec, CodecIdentity};
use postretro_level_format::sky::{SKY_VERSION, SkySection};
use postretro_sky::{Assembled, AssembledSky, CheckedSky, SkyImageFiles, SkyWarning};
use serde::{Deserialize, Serialize};

use crate::cache::{CacheKey, StageCache};

/// Cache stage for a level's skies, before its faces place them.
pub(crate) const SKY_STAGE_ID: &str = "sky";
/// Bump when the same skies and images would assemble to other bytes, or to
/// other warnings.
pub(crate) const SKY_STAGE_VERSION: u32 = 1;

/// A mod's `textures/` directory.
pub(crate) struct ModTextures(pub(crate) PathBuf);

impl SkyImageFiles for ModTextures {
    fn read(&self, name: &str) -> io::Result<Option<Vec<u8>>> {
        match std::fs::read(self.0.join(format!("{name}.png"))) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// [`postretro_sky::assemble`], through `cache` when the build has one. A warm
/// build repeats every warning.
pub(crate) fn bake_skies(
    skies: &[CheckedSky],
    files: &dyn SkyImageFiles,
    codec: BlockCodec,
    cache: Option<&StageCache>,
) -> Assembled {
    // An image that cannot be read may read on the next build, so nothing is
    // remembered of this one.
    let keyed = cache.and_then(|cache| Some((cache, key(skies, files, codec)?)));
    if let Some((cache, key)) = &keyed {
        let served = cache.get(key).and_then(unpack);
        let outcome = if served.is_some() { "hit" } else { "miss" };
        log::info!("[cache] {SKY_STAGE_ID} {outcome}");
        if let Some(served) = served {
            return served;
        }
    }
    let baked = postretro_sky::assemble(skies, files, codec);
    if let Some((cache, key)) = &keyed {
        store(cache, key, &baked);
    }
    baked
}

fn key(skies: &[CheckedSky], files: &dyn SkyImageFiles, codec: BlockCodec) -> Option<CacheKey> {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&SKY_VERSION.to_le_bytes());
    CodecIdentity::current(codec).fold_into(&mut hasher);
    let values = serde_json::to_vec(skies).ok()?;
    hasher.update(&(values.len() as u64).to_le_bytes());
    hasher.update(&values);
    // The names follow from the values, so only what each holds is added.
    for name in postretro_sky::image_files(skies) {
        match files.read(&name).ok()? {
            Some(bytes) => hasher.update(&[1]).update(blake3::hash(&bytes).as_bytes()),
            None => hasher.update(&[0]),
        };
    }
    Some(CacheKey::new(
        SKY_STAGE_ID,
        SKY_STAGE_VERSION,
        hasher.finalize().as_bytes(),
    ))
}

/// What a build says of its skies and stores nowhere in the level.
#[derive(Serialize, Deserialize)]
struct Said {
    skies: Vec<AssembledSky>,
    warnings: Vec<SkyWarning>,
}

/// The entry is the section, empty when no sky survived, then [`Said`], then
/// its length: cutting that tail off leaves the section where it was read.
fn store(cache: &StageCache, key: &CacheKey, baked: &Assembled) {
    let said = Said {
        skies: baked.skies.clone(),
        warnings: baked.warnings.clone(),
    };
    let Ok(said) = serde_json::to_vec(&said) else {
        return;
    };
    let section = (!baked.section.skies.is_empty()).then_some(&baked.section);
    let section_len = section.map_or(0, SkySection::byte_len);
    let len = section_len as u64 + said.len() as u64 + 4;
    cache.put_streamed(key, len, |writer: &mut dyn Write| {
        if let Some(section) = section {
            section.write_to(writer)?;
        }
        writer.write_all(&said)?;
        writer.write_all(&(said.len() as u32).to_le_bytes())
    });
}

fn unpack(mut entry: Vec<u8>) -> Option<Assembled> {
    let said_end = entry.len().checked_sub(4)?;
    let said_len = u32::from_le_bytes(entry[said_end..].try_into().ok()?);
    let section_len = said_end.checked_sub(said_len as usize)?;
    let Said { skies, warnings } = serde_json::from_slice(&entry[section_len..said_end]).ok()?;
    entry.truncate(section_len);
    let section = if entry.is_empty() {
        SkySection::default()
    } else {
        SkySection::from_bytes(entry).ok()?
    };
    (section.skies.len() == skies.len()).then_some(Assembled {
        section,
        skies,
        warnings,
    })
}

#[cfg(test)]
#[path = "sky_bake_tests.rs"]
mod tests;
