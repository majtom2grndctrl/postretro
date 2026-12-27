// Asset-level sprite texture arrays: their GPU resources, the per-level cache
// and the upload from a baked file or decoded PNG frames.
// See: context/lib/rendering_pipeline.md §7.4

use std::collections::{HashMap, hash_map::Entry};

use postretro_level_format::prm::PrmSlots;
use postretro_level_format::sprite_collection::{find_sprite_collection, is_loose_sprite};
use postretro_render_cpu::loaded_texture::slot_layer_levels;
use postretro_render_cpu::smoke::{load_collection_frames, load_sprite_frames};

use super::array_plan::{log_sprite_frame_count_past_device_limit, plan_sprite_array};
use super::baked::{SpriteTextureLimits, load_baked_sprite_array};
use super::{SmokePass, SpriteCollectionAssetSource};
use crate::render::gpu_create::GpuCreate;
use crate::render::loaded_texture::{prm_format_to_wgpu, upload_texture_array_data};
use crate::render::{GpuDevice, GpuTexture};

/// Asset-intrinsic GPU resources shared by every collection id that resolves to
/// one asset reference. The texture arrays/views live here rather than in a
/// collection's draw binding so differing draw contracts do not multiply VRAM.
pub(super) struct SpriteAssetResources {
    /// Owns the diffuse array alongside its retained view.
    #[allow(dead_code)]
    pub(super) diffuse_texture: GpuTexture,
    pub(super) diffuse_view: wgpu::TextureView,
    /// Owns the baked specular resource alongside its retained view.
    #[allow(dead_code)]
    pub(super) specular_texture: Option<GpuTexture>,
    /// Baked optional specular array. Shimmer binds it only when the same
    /// `NORMAL`-slot predicate that enables shimmer is true.
    pub(super) specular_view: Option<wgpu::TextureView>,
    /// Owns the baked normal resource alongside its retained view.
    #[allow(dead_code)]
    pub(super) normal_texture: Option<GpuTexture>,
    /// Baked optional normal array. Its presence classifies the collection as
    /// shimmer and selects the fragment static-specular path.
    pub(super) normal_view: Option<wgpu::TextureView>,
    /// Slots parsed from the baked file. Decoded assets are diffuse-only.
    pub(super) slot_mask: PrmSlots,
    /// Baked sidecars need their asset-specific mip clamp. Decoded PNG assets
    /// continue using the pass-wide single-mip sampler.
    pub(super) baked_lod_max_clamp: Option<f32>,
}

/// The level-owned asset cache beneath the collection-id draw cache.
///
/// It deliberately tracks the collection-id → asset relation separately from
/// the uploaded resources so the relationship is testable without a GPU.
pub(super) struct SpriteAssetCache<T> {
    pub(super) assets: HashMap<String, T>,
    pub(super) collection_assets: HashMap<String, String>,
}

impl<T> SpriteAssetCache<T> {
    pub(super) fn new() -> Self {
        Self {
            assets: HashMap::new(),
            collection_assets: HashMap::new(),
        }
    }

    /// Upload once per asset reference. A failed upload is not cached so its
    /// collection id is not recorded as registered.
    pub(super) fn get_or_try_upload(
        &mut self,
        asset: &str,
        upload: impl FnOnce() -> Option<T>,
    ) -> Option<bool> {
        match self.assets.entry(asset.to_string()) {
            Entry::Occupied(_) => Some(false),
            Entry::Vacant(entry) => {
                let resource = upload()?;
                entry.insert(resource);
                Some(true)
            }
        }
    }

    pub(super) fn resource(&self, asset: &str) -> Option<&T> {
        self.assets.get(asset)
    }

    pub(super) fn record_collection(&mut self, collection_id: &str, asset: &str) {
        let previous = self
            .collection_assets
            .insert(collection_id.to_string(), asset.to_string());
        debug_assert!(
            previous.is_none(),
            "duplicate collection ids must be rejected before asset-cache registration"
        );
    }

    /// GPU-free ownership seam: true iff both registered collection ids point
    /// to the same currently-uploaded asset array.
    #[cfg(test)]
    pub(super) fn collection_ids_share_uploaded_array(&self, left: &str, right: &str) -> bool {
        let Some(left_asset) = self.collection_assets.get(left) else {
            return false;
        };
        let Some(right_asset) = self.collection_assets.get(right) else {
            return false;
        };
        left_asset == right_asset && self.assets.contains_key(left_asset)
    }

    #[cfg(test)]
    pub(super) fn uploaded_asset_count(&self) -> usize {
        self.assets.len()
    }
}

impl SmokePass {
    /// Upload one asset's frame arrays: a collection's from its baked file, or
    /// from its PNGs when that is missing; a loose image's from its PNG. `None`
    /// when there is nothing to draw, which is logged.
    pub(super) fn upload_sprite_asset(
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        source: &SpriteCollectionAssetSource<'_>,
    ) -> Option<SpriteAssetResources> {
        let &SpriteCollectionAssetSource {
            asset,
            texture_roots,
            prm_cache_root,
        } = source;
        let collection = if is_loose_sprite(asset) {
            None
        } else {
            let found = find_sprite_collection(texture_roots, asset);
            if found.is_none() {
                log::warn!("[Smoke] no sprite folder holds frames for '{asset}'; it draws nothing");
                return None;
            }
            found
        };
        let limits = device.limits();
        let sprite_texture_limits = SpriteTextureLimits {
            max_texture_array_layers: limits.max_texture_array_layers,
            max_texture_dimension_2d: limits.max_texture_dimension_2d,
        };
        let baked_sprite = collection.as_ref().and_then(|collection| {
            load_baked_sprite_array(collection, prm_cache_root, sprite_texture_limits)
        });
        if let Some((header, slots, baked_plan)) = baked_sprite {
            let diffuse_slot = slots[0]
                .as_ref()
                .expect("baked sprite plan requires a parsed diffuse slot");
            debug_assert!(u32::from(diffuse_slot.level_count) <= baked_plan.mip_level_count);
            let diffuse_layers = slot_layer_levels(diffuse_slot, header.layer_count);
            let (diffuse_texture, diffuse_view) = upload_texture_array_data(
                device,
                queue,
                prm_format_to_wgpu(diffuse_slot.format),
                &diffuse_layers,
                baked_plan.array_layer_count,
                u32::from(diffuse_slot.level_count),
                &format!("Baked Sprite Diffuse Array: {asset}"),
            );

            let (specular_texture, specular_view) = if header.slot_mask.contains(PrmSlots::SPECULAR)
            {
                let slot = slots[1]
                    .as_ref()
                    .expect("baked sprite plan requires declared specular slots to parse");
                debug_assert!(u32::from(slot.level_count) <= baked_plan.mip_level_count);
                let layers = slot_layer_levels(slot, header.layer_count);
                let (texture, view) = upload_texture_array_data(
                    device,
                    queue,
                    prm_format_to_wgpu(slot.format),
                    &layers,
                    baked_plan.array_layer_count,
                    u32::from(slot.level_count),
                    &format!("Baked Sprite Specular Array: {asset}"),
                );
                (Some(texture), Some(view))
            } else {
                (None, None)
            };
            let (normal_texture, normal_view) = if header.slot_mask.contains(PrmSlots::NORMAL) {
                let slot = slots[2]
                    .as_ref()
                    .expect("baked sprite plan requires declared normal slots to parse");
                debug_assert!(u32::from(slot.level_count) <= baked_plan.mip_level_count);
                let layers = slot_layer_levels(slot, header.layer_count);
                let (texture, view) = upload_texture_array_data(
                    device,
                    queue,
                    prm_format_to_wgpu(slot.format),
                    &layers,
                    baked_plan.array_layer_count,
                    u32::from(slot.level_count),
                    &format!("Baked Sprite Normal Array: {asset}"),
                );
                (Some(texture), Some(view))
            } else {
                (None, None)
            };

            return Some(SpriteAssetResources {
                diffuse_texture,
                diffuse_view,
                specular_texture,
                specular_view,
                normal_texture,
                normal_view,
                slot_mask: header.slot_mask,
                baked_lod_max_clamp: Some(baked_plan.lod_max_clamp),
            });
        }

        let frames = match &collection {
            Some(collection) => load_collection_frames(collection),
            None => load_sprite_frames(texture_roots, asset),
        }
        .unwrap_or_default();
        let max_texture_array_layers = limits.max_texture_array_layers;
        let max_edge = limits.max_texture_dimension_2d;
        if frames
            .iter()
            .any(|frame| frame.width > max_edge || frame.height > max_edge)
        {
            log::error!(
                "[Smoke] Asset '{asset}' is wider or taller than device maxTextureDimension2D {max_edge}; it draws nothing"
            );
            device.withhold("sprite images");
            return None;
        }
        let Some(plan) = plan_sprite_array(&frames, max_texture_array_layers) else {
            log::warn!("[Smoke] Asset '{asset}' has no frame that can be read; it draws nothing");
            return None;
        };
        if plan.over_layer_limit() {
            log_sprite_frame_count_past_device_limit(
                asset,
                plan.requested_frame_count,
                max_texture_array_layers,
            );
            device.withhold("sprite animation frames");
        }
        let frames = plan.frames;
        let width = plan.width;
        let height = plan.height;
        let frame_count = plan.frame_count();
        let diffuse_texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some(&format!("Sprite Frame Array: {asset}")),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: frame_count,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (layer, frame) in frames.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &diffuse_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &frame.data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
        }
        let diffuse_view = diffuse_texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some(&format!("Sprite Frame Array View: {asset}")),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            mip_level_count: Some(1),
            array_layer_count: Some(frame_count),
            ..Default::default()
        });
        Some(SpriteAssetResources {
            diffuse_texture,
            diffuse_view,
            specular_texture: None,
            specular_view: None,
            normal_texture: None,
            normal_view: None,
            slot_mask: PrmSlots::DIFFUSE,
            baked_lod_max_clamp: None,
        })
    }
}
