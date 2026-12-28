// CPU half of baked `.prm` texture loading: sidecar read, parse, slot plan.
// See: context/lib/boot_sequence.md §2 · context/lib/rendering_pipeline.md §3

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use postretro_level_format::prm::{
    PrmFile, PrmFormat, PrmHeader, PrmReadError, PrmSlot, cache_filename_for_key,
};
use postretro_level_format::prm_key::parse_blake3_key;
use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
use postretro_render_data::material::TextureMaterial;

use crate::emissive_flash::EmissiveFlashSource;
use crate::loaded_texture::{TextureSlotPlan, TextureSlotPolicy, slot_levels, texture_slot_plan};
use crate::material_plan::{SubmeshMaterialPlan, plan_submesh_materials};
use crate::model_glow_source::model_glow_source;
use crate::surface_depth::{
    CutoutHoles, SURFACE_MAP_RG_BYTES_PER_TEXEL, SURFACE_MAP_RGBA_BYTES_PER_TEXEL,
};

/// Edge of the checkerboard diffuse placeholder every unusable world or model
/// material binds; UV normalize reads it for those materials.
pub const PLACEHOLDER_DIFFUSE_SIZE: u32 = 64;

/// One material's parsed sidecar, ready for the renderer's GPU pass. Owns its
/// bytes, so it can cross threads.
#[derive(Debug)]
pub enum PreparedTexture {
    /// Every slot takes its placeholder: no key, a zero key, or a sidecar that
    /// could not be read or planned. The reason was already logged.
    Placeholder,
    /// A single-layer sidecar. Slot errors stay per slot: the GPU pass warns
    /// and binds that slot's placeholder.
    Bundle {
        name: String,
        slots: [Result<PrmSlot, PrmReadError>; 4],
        plan: TextureSlotPlan,
    },
}

/// Where [`prepare_world_textures`] spent its time. Log-only.
#[derive(Debug, Default, Clone, Copy)]
pub struct TexturePrepTiming {
    /// `std::fs::read` of every `.prm` sidecar.
    pub read: Duration,
    /// `PrmFile::from_bytes_partial`: header decode and the per-slot payload copy.
    pub parse: Duration,
    /// Sidecar files read (a key shared by several names reads once per name).
    pub files_read: usize,
    /// Total bytes those reads returned.
    pub bytes_read: usize,
}

/// The CPU pass over one level's world materials, parallel to its texture names.
#[derive(Debug)]
pub struct PreparedWorldTextures {
    pub entries: Vec<PreparedTexture>,
    /// Parallel to `entries`: each cutout's holes, from the slots it uploads;
    /// [`CutoutHoles::NONE`] for any other texture. Measured here, off the
    /// upload thread, because a large texture's takes milliseconds.
    pub cutout_holes: Vec<CutoutHoles>,
    pub timing: TexturePrepTiming,
}

/// The CPU half of one skinned model's materials: its submeshes grouped by
/// (material key, glow strength), and each distinct key's bundle sidecar
/// read, parsed and planned, parallel to `plan.distinct_keys`. The renderer's
/// GPU pass uploads one texture bundle per distinct key and builds one bind
/// group per distinct material (`plan.materials`) over it.
#[derive(Debug)]
pub struct PreparedModelMaterials {
    pub plan: SubmeshMaterialPlan,
    pub textures: Vec<PreparedTexture>,
    /// What the photosensitivity limiter judges the model's glow by.
    pub glow_source: EmissiveFlashSource,
}

// Compile-time guard: prepared products cross from load prep to the
// renderer's upload thread.
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<PreparedWorldTextures>();
    assert_send::<PreparedTexture>();
    assert_send::<PreparedModelMaterials>();
};

/// Plans a `texture_2d` upload, or `None` when the sidecar is layered: the
/// one-chain mip slicer must never see a layer-major payload.
pub fn d2_texture_slot_plan(
    header: &PrmHeader,
    slot_results: &[Result<PrmSlot, PrmReadError>; 4],
    policy: TextureSlotPolicy,
) -> Option<TextureSlotPlan> {
    (header.layer_count == 1).then(|| texture_slot_plan(slot_results, policy))
}

/// Read, parse and plan every world-material sidecar the PRL references.
/// `texture_names[i]` pairs with `keys.keys[i]`; an all-zero key is a silent
/// placeholder. A missing key, an unreadable file, a header error or a layered
/// sidecar warns once and degrades that entry to a placeholder.
/// `texture_materials` is parallel to the names and says which are cutouts,
/// whose holes are measured; a name past its end is not one.
pub fn prepare_world_textures(
    texture_names: &[String],
    keys: &TextureCacheKeysSection,
    prm_cache_root: &Path,
    texture_materials: &[TextureMaterial],
) -> PreparedWorldTextures {
    let mut entries = Vec::with_capacity(texture_names.len());
    let mut timing = TexturePrepTiming::default();

    for (i, name) in texture_names.iter().enumerate() {
        let key = match keys.keys.get(i) {
            Some(k) => *k,
            None => {
                // PRL out of sync with TextureCacheKeys — log once per entry.
                log::warn!(
                    "[Loader] texture '{name}' index {i} has no cache key — using placeholders"
                );
                entries.push(PreparedTexture::Placeholder);
                continue;
            }
        };

        if key == [0u8; 32] {
            // Zero key signals "no source PNG" (e.g., compiler couldn't resolve
            // the name). Silent placeholder by design.
            entries.push(PreparedTexture::Placeholder);
            continue;
        }

        let prm_path = prm_cache_root.join(format!("{}.prm", cache_filename_for_key(&key)));
        let read_started = Instant::now();
        let read_result = std::fs::read(&prm_path);
        timing.read += read_started.elapsed();
        let bytes = match read_result {
            Ok(b) => {
                timing.files_read += 1;
                timing.bytes_read += b.len();
                b
            }
            Err(err) => {
                log::warn!(
                    "[Loader] texture '{name}': cannot read {} : {err} — using placeholders",
                    prm_path.display(),
                );
                entries.push(PreparedTexture::Placeholder);
                continue;
            }
        };

        let parse_started = Instant::now();
        let (header_result, slots) = PrmFile::from_bytes_partial(&bytes);
        timing.parse += parse_started.elapsed();
        let header = match header_result {
            Ok(header) => header,
            Err(e) => {
                log::warn!(
                    "[Loader] texture '{name}': .prm header error: {e:?} — using placeholders"
                );
                entries.push(PreparedTexture::Placeholder);
                continue;
            }
        };

        let Some(plan) = d2_texture_slot_plan(&header, &slots, TextureSlotPolicy::WorldBundle)
        else {
            log::warn!(
                "[Loader] texture '{name}': .prm declares {} layers, but world textures require exactly 1 — using placeholders",
                header.layer_count,
            );
            entries.push(PreparedTexture::Placeholder);
            continue;
        };

        entries.push(PreparedTexture::Bundle {
            name: name.clone(),
            slots,
            plan,
        });
    }

    let cutout_holes = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| match texture_materials.get(index) {
            Some(material) if material.cutout => prepared_cutout_holes(entry),
            _ => CutoutHoles::NONE,
        })
        .collect();
    PreparedWorldTextures {
        entries,
        cutout_holes,
        timing,
    }
}

/// The holes of one cutout, from the finest levels of the two slots uploaded for
/// it. [`CutoutHoles::NONE`] unless both are, and the specular slot is a surface
/// map: without a height there is no wall to close a hole.
fn prepared_cutout_holes(prepared: &PreparedTexture) -> CutoutHoles {
    let PreparedTexture::Bundle { slots, plan, .. } = prepared else {
        return CutoutHoles::NONE;
    };
    let (Ok(diffuse), Ok(specular)) = (&slots[0], &slots[1]) else {
        return CutoutHoles::NONE;
    };
    if !plan.consume[0] || !plan.consume[1] || !plan.reads_surface_map {
        return CutoutHoles::NONE;
    }
    slot_cutout_holes(diffuse, specular)
}

/// [`prepared_cutout_holes`] over the two decoded slots.
fn slot_cutout_holes(diffuse: &PrmSlot, specular: &PrmSlot) -> CutoutHoles {
    // The two formats the renderer binds as a surface map.
    let bytes_per_texel = match specular.format {
        PrmFormat::Rg8Unorm => SURFACE_MAP_RG_BYTES_PER_TEXEL,
        PrmFormat::Rgba8Unorm => SURFACE_MAP_RGBA_BYTES_PER_TEXEL,
        _ => return CutoutHoles::NONE,
    };
    if diffuse.format != PrmFormat::Rgba8UnormSrgb {
        return CutoutHoles::NONE;
    }
    match (slot_levels(diffuse).first(), slot_levels(specular).first()) {
        (Some(&colour), Some(&height)) => CutoutHoles::measure(colour, height, bytes_per_texel),
        _ => CutoutHoles::NONE,
    }
}

/// Read, parse and plan one model material bundle from the shared `.prm`
/// cache. A model binds every slot a world face does but never reads the
/// specular slot's surface map: its `_h` sibling is ignored.
pub fn prepare_model_texture(name: &str, key: [u8; 32], prm_cache_root: &Path) -> PreparedTexture {
    prepare_model_texture_with(name, key, prm_cache_root, &mut |path| std::fs::read(path))
}

/// The sidecar a model material bundle reads: `<root>/<key>.prm`, or
/// `None` for the zero key, whose texture is the placeholder and reads no
/// file.
pub fn model_sidecar_path(key: [u8; 32], prm_cache_root: &Path) -> Option<PathBuf> {
    (key != [0u8; 32]).then(|| prm_cache_root.join(format!("{}.prm", cache_filename_for_key(&key))))
}

/// Every sidecar a skinned model's materials read, given its submeshes'
/// material keys in submesh order: one per distinct key that reads a file,
/// in the order [`prepare_model_materials`] reads them, paired with its key.
pub fn model_material_sidecar_paths(
    material_keys: &[String],
    prm_cache_root: &Path,
) -> Vec<([u8; 32], PathBuf)> {
    let mut distinct: Vec<&str> = Vec::new();
    for key in material_keys {
        if !distinct.contains(&key.as_str()) {
            distinct.push(key);
        }
    }
    distinct
        .into_iter()
        .filter_map(|key_hex| {
            let key = parse_blake3_key(key_hex);
            model_sidecar_path(key, prm_cache_root).map(|path| (key, path))
        })
        .collect()
}

/// Every sidecar one skinned model's materials read, read once: what a
/// content-keyed model cache hashes, and what a cache miss then prepares the
/// materials from without reading a file again. An unreadable sidecar keeps
/// its error, which degrades exactly as a direct read's would.
#[derive(Debug)]
pub struct ModelSidecars {
    entries: Vec<ModelSidecar>,
}

#[derive(Debug)]
struct ModelSidecar {
    key: [u8; 32],
    path: PathBuf,
    bytes: Option<std::io::Result<Vec<u8>>>,
}

impl ModelSidecars {
    /// Read the sidecars a model whose submeshes carry `material_keys` (in
    /// submesh order) reads, in the order its preparation reads them.
    pub fn read(material_keys: &[String], prm_cache_root: &Path) -> Self {
        Self {
            entries: model_material_sidecar_paths(material_keys, prm_cache_root)
                .into_iter()
                .map(|(key, path)| ModelSidecar {
                    bytes: Some(std::fs::read(&path)),
                    key,
                    path,
                })
                .collect(),
        }
    }

    /// Each sidecar's key and bytes, in read order; `None` bytes for one
    /// that could not be read.
    pub fn contents(&self) -> impl Iterator<Item = ([u8; 32], Option<&[u8]>)> {
        self.entries.iter().map(|entry| {
            let bytes = match &entry.bytes {
                Some(Ok(bytes)) => Some(bytes.as_slice()),
                _ => None,
            };
            (entry.key, bytes)
        })
    }

    /// The model's materials, prepared from these bytes: what
    /// [`prepare_model_materials`] builds from the file system.
    pub fn prepare(
        mut self,
        submeshes: &[postretro_model::gltf_loader::Submesh],
        prm_cache_root: &Path,
    ) -> PreparedModelMaterials {
        prepare_model_materials_with(submeshes, prm_cache_root, &mut |path| {
            match self
                .entries
                .iter_mut()
                .find(|entry| entry.path == path)
                .and_then(|entry| entry.bytes.take())
            {
                Some(bytes) => bytes,
                // Not read up front (submeshes from another source): read now.
                None => std::fs::read(path),
            }
        })
    }
}

/// [`prepare_model_texture`] with the sidecar's bytes from
/// `read_sidecar` instead of the file system: a caller that already read
/// them (to hash them) hands them over, and the same failures degrade the
/// same way.
pub fn prepare_model_texture_with(
    name: &str,
    key: [u8; 32],
    prm_cache_root: &Path,
    read_sidecar: &mut dyn FnMut(&Path) -> std::io::Result<Vec<u8>>,
) -> PreparedTexture {
    let Some(prm_path) = model_sidecar_path(key, prm_cache_root) else {
        return PreparedTexture::Placeholder;
    };
    let bytes = match read_sidecar(&prm_path) {
        Ok(bytes) => bytes,
        Err(err) => {
            log::warn!(
                "[Loader] model texture '{name}': cannot read {} : {err} — using placeholders. \
                 A model's sidecar is named for its base-color PNG and every sibling map \
                 beside it: run `postretro bake-model-textures <model.gltf>` after adding, \
                 changing or removing one",
                prm_path.display(),
            );
            return PreparedTexture::Placeholder;
        }
    };

    let (header_result, slots) = PrmFile::from_bytes_partial(&bytes);
    let header = match header_result {
        Ok(header) => header,
        Err(err) => {
            log::warn!(
                "[Loader] model texture '{name}': .prm header error: {err:?} — using placeholders"
            );
            return PreparedTexture::Placeholder;
        }
    };
    let Some(plan) = d2_texture_slot_plan(&header, &slots, TextureSlotPolicy::ModelBundle) else {
        log::warn!(
            "[Loader] model texture '{name}': .prm declares {} layers, but model textures require exactly 1 — using placeholders",
            header.layer_count,
        );
        return PreparedTexture::Placeholder;
    };
    PreparedTexture::Bundle {
        name: name.to_string(),
        slots,
        plan,
    }
}

/// Plan one skinned model's submesh materials and prepare each distinct
/// key's texture bundle from the shared `.prm` cache. A
/// key that is not 64 hex digits reads as the zero key, whose texture is the
/// placeholder. Never fails: an unusable sidecar degrades to a placeholder
/// with a warning.
pub fn prepare_model_materials(
    submeshes: &[postretro_model::gltf_loader::Submesh],
    prm_cache_root: &Path,
) -> PreparedModelMaterials {
    prepare_model_materials_with(submeshes, prm_cache_root, &mut |path| std::fs::read(path))
}

/// [`prepare_model_materials`] with each sidecar's bytes from
/// `read_sidecar`, called once per distinct key that reads a file, at the
/// path [`model_material_sidecar_paths`] names.
pub fn prepare_model_materials_with(
    submeshes: &[postretro_model::gltf_loader::Submesh],
    prm_cache_root: &Path,
    read_sidecar: &mut dyn FnMut(&Path) -> std::io::Result<Vec<u8>>,
) -> PreparedModelMaterials {
    let plan = plan_submesh_materials(submeshes);
    let textures: Vec<PreparedTexture> = plan
        .distinct_keys
        .iter()
        .map(|key_hex| {
            prepare_model_texture_with(
                key_hex,
                parse_blake3_key(key_hex),
                prm_cache_root,
                read_sidecar,
            )
        })
        .collect();
    let glow_source = model_glow_source(&plan, &textures);
    PreparedModelMaterials {
        plan,
        textures,
        glow_source,
    }
}

#[cfg(test)]
#[path = "texture_prep_cutout_tests.rs"]
mod cutout_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::prm::{PrmSlots, STAGE_VERSION};

    fn diffuse_prm(layer_count: u16) -> Vec<u8> {
        let slot = PrmSlot {
            format: PrmFormat::Rgba8UnormSrgb,
            width: 1,
            height: 1,
            level_count: 1,
            payload: [0x11, 0x22, 0x33, 0xFF].repeat(usize::from(layer_count)),
        };
        PrmFile {
            header: PrmHeader {
                stage_version: STAGE_VERSION,
                slot_mask: PrmSlots::DIFFUSE,
                bundle_hash: [0xA5; 32],
                total_body_bytes: 0,
                layer_count,
            },
            slots: [Some(slot), None, None, None],
        }
        .to_bytes()
        .expect("fixture serializes")
    }

    fn write_prm(root: &Path, key: [u8; 32], bytes: &[u8]) {
        std::fs::write(
            root.join(format!("{}.prm", cache_filename_for_key(&key))),
            bytes,
        )
        .unwrap();
    }

    fn hex(key: [u8; 32]) -> String {
        key.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    // The sidecars a model cache reads up front are exactly the ones model
    // prep reads (distinct, non-zero keys, in first-use order), and preparing
    // from those bytes equals preparing from the file system, an unreadable
    // and a garbled sidecar included.
    #[test]
    fn model_sidecars_read_once_prepare_what_the_file_system_prepares() {
        let dir = tempfile::tempdir().unwrap();
        let (good, garbled, missing) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        write_prm(dir.path(), good, &diffuse_prm(1));
        write_prm(dir.path(), garbled, b"not a prm file at all");
        let keys = [
            hex(good),
            "0".repeat(64),
            hex(garbled),
            hex(good),
            hex(missing),
        ];
        let submeshes: Vec<postretro_model::gltf_loader::Submesh> = keys
            .iter()
            .enumerate()
            .map(|(index, key)| postretro_model::gltf_loader::Submesh {
                material_key: key.clone(),
                emissive_strength: 0.0,
                indices: (index as u32 * 3)..(index as u32 * 3 + 3),
            })
            .collect();
        let paths = model_material_sidecar_paths(&keys, dir.path());
        assert_eq!(
            paths.iter().map(|(key, _)| *key).collect::<Vec<_>>(),
            [good, garbled, missing]
        );
        let sidecars = ModelSidecars::read(&keys, dir.path());
        let present: Vec<bool> = sidecars
            .contents()
            .map(|(_, bytes)| bytes.is_some())
            .collect();
        assert_eq!(present, [true, true, false]);
        let from_bytes = sidecars.prepare(&submeshes, dir.path());
        let from_disk = prepare_model_materials(&submeshes, dir.path());
        assert_eq!(from_bytes.plan, from_disk.plan);
        assert_eq!(
            format!("{:?}", from_bytes.textures),
            format!("{:?}", from_disk.textures)
        );
    }

    #[test]
    fn prepare_world_textures_degrades_each_unusable_sidecar_to_a_placeholder() {
        let dir = tempfile::tempdir().unwrap();
        let good = [1u8; 32];
        let bad_header = [2u8; 32];
        let layered = [3u8; 32];
        let unreadable = [4u8; 32];
        write_prm(dir.path(), good, &diffuse_prm(1));
        write_prm(dir.path(), bad_header, b"not a prm file at all");
        write_prm(dir.path(), layered, &diffuse_prm(2));

        let names: Vec<String> = [
            "good",
            "zero",
            "unreadable",
            "bad_header",
            "layered",
            "keyless",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        // Five keys for six names: the last name has no cache key.
        let keys = TextureCacheKeysSection {
            keys: vec![good, [0u8; 32], unreadable, bad_header, layered],
        };

        let prepared = prepare_world_textures(&names, &keys, dir.path(), &[]);

        assert_eq!(prepared.entries.len(), names.len());
        match &prepared.entries[0] {
            PreparedTexture::Bundle { name, slots, plan } => {
                assert_eq!(name, "good");
                assert!(slots[0].is_ok());
                assert!(matches!(slots[1], Err(PrmReadError::NotPresent)));
                assert_eq!(plan.consume, [true; 4]);
                assert_eq!(plan.mip_count, 1);
            }
            PreparedTexture::Placeholder => panic!("a valid sidecar must prepare a bundle"),
        }
        for (i, entry) in prepared.entries.iter().enumerate().skip(1) {
            assert!(
                matches!(entry, PreparedTexture::Placeholder),
                "entry {i} ({}) must degrade to a placeholder",
                names[i],
            );
        }
        // Good, bad-header and layered files were read; the zero key, the
        // missing file and the keyless name read nothing.
        assert_eq!(prepared.timing.files_read, 3);
    }

    #[test]
    fn prepare_model_texture_binds_the_whole_bundle_without_its_surface_map() {
        let dir = tempfile::tempdir().unwrap();
        let key = [7u8; 32];
        write_prm(dir.path(), key, &diffuse_prm(1));

        let PreparedTexture::Bundle { plan, .. } = prepare_model_texture("model", key, dir.path())
        else {
            panic!("a valid sidecar must prepare a bundle");
        };
        assert_eq!(plan.consume, [true; 4]);
        assert!(!plan.reads_surface_map);
        assert!(matches!(
            prepare_model_texture("model", [0u8; 32], dir.path()),
            PreparedTexture::Placeholder
        ));
        assert!(matches!(
            prepare_model_texture("model", [8u8; 32], dir.path()),
            PreparedTexture::Placeholder
        ));
    }

    // One prepared bundle per distinct key, parallel to the plan, keyed by
    // the hex the submesh carries; a malformed key reads as the placeholder.
    #[test]
    fn prepare_model_materials_prepares_one_bundle_per_distinct_key() {
        use postretro_model::gltf_loader::Submesh;
        let dir = tempfile::tempdir().unwrap();
        let key = [7u8; 32];
        write_prm(dir.path(), key, &diffuse_prm(1));
        let hex: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
        let submesh = |material_key: &str, start: u32| Submesh {
            material_key: material_key.to_string(),
            emissive_strength: 0.0,
            indices: start..start + 3,
        };
        let submeshes = [submesh(&hex, 0), submesh("not-a-key", 3), submesh(&hex, 6)];
        let prepared = prepare_model_materials(&submeshes, dir.path());
        assert_eq!(prepared.plan, plan_submesh_materials(&submeshes));
        assert_eq!(prepared.textures.len(), 2);
        assert!(matches!(
            &prepared.textures[0],
            PreparedTexture::Bundle { name, .. } if *name == hex
        ));
        assert!(matches!(prepared.textures[1], PreparedTexture::Placeholder));
    }

    // Regression: parsed multi-layer PRMs reached the legacy one-chain mip
    // slicer, panicking in debug and uploading only layer 0 in release.
    #[test]
    fn d2_world_and_model_planning_rejects_multi_layer_prm() {
        let bytes = diffuse_prm(2);
        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        let header = header.expect("multi-layer header parses");

        assert!(
            slots[0].is_ok(),
            "fixture must contain valid layer payloads"
        );
        assert!(
            d2_texture_slot_plan(&header, &slots, TextureSlotPolicy::WorldBundle).is_none(),
            "world D2 upload must fall back before mip planning"
        );
        assert!(
            d2_texture_slot_plan(&header, &slots, TextureSlotPolicy::ModelBundle).is_none(),
            "model D2 upload must fall back before mip planning"
        );
    }

    // Regression: a hand-authored 2x2 BC5 normal declared zero mips, then the
    // D2 upload path indexed an empty level list as if mip 0 existed.
    #[test]
    fn d2_world_planning_degrades_zero_mip_bc5_normal_to_placeholder() {
        const HEADER_SIZE: usize = 45;
        const SLOT_HEADER_SIZE: usize = 12;
        let mut bytes = vec![0u8; HEADER_SIZE + SLOT_HEADER_SIZE];
        bytes[0..4].copy_from_slice(b"PRM\x02");
        bytes[4] = STAGE_VERSION;
        bytes[5] = PrmSlots::NORMAL.bits();
        bytes[39..43].copy_from_slice(&(SLOT_HEADER_SIZE as u32).to_le_bytes());
        bytes[43..45].copy_from_slice(&1u16.to_le_bytes());
        bytes[HEADER_SIZE] = PrmFormat::Bc5RgUnorm as u8;
        bytes[HEADER_SIZE + 2..HEADER_SIZE + 4].copy_from_slice(&2u16.to_le_bytes());
        bytes[HEADER_SIZE + 4..HEADER_SIZE + 6].copy_from_slice(&2u16.to_le_bytes());
        // level_count and payload_bytes remain zero.

        let (header, slots) = PrmFile::from_bytes_partial(&bytes);
        let header = header.expect("slot failure must not poison the header");
        assert!(matches!(
            &slots[2],
            Err(PrmReadError::EmptyMipChain {
                slot: 2,
                format: PrmFormat::Bc5RgUnorm,
                width: 2,
                height: 2,
            })
        ));

        let plan = d2_texture_slot_plan(&header, &slots, TextureSlotPolicy::WorldBundle)
            .expect("single-layer world bundle still produces a placeholder plan");
        assert!(
            plan.consume[2],
            "the slot error routes through placeholder upload"
        );
        assert_eq!(
            plan.mip_count, 1,
            "no valid mip chain disables mip filtering"
        );
    }
}
