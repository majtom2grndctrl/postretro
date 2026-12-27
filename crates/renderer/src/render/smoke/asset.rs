// Asset-level sprite texture arrays: their GPU resources, the per-level cache
// and the upload from a baked sidecar or decoded PNG frames.
// See: context/lib/rendering_pipeline.md §7.4

use std::collections::{HashMap, hash_map::Entry};
use std::path::Path;

use postretro_level_format::prm::PrmSlots;
use postretro_level_format::sprite_collection::{SpriteSlot, collection_frame_paths};
use postretro_render_cpu::loaded_texture::slot_layer_levels;

use super::SmokePass;
use super::array_plan::{
    SpriteArrayFallback, log_sprite_frame_count_past_device_limit, plan_sprite_array,
    warn_sprite_array_invalid_input,
};
use super::baked::{
    SpriteTextureLimits, load_baked_sprite_array, should_attempt_baked_sprite_load,
};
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
    /// Number of animation frames. One for a fallback array layer.
    pub(super) frame_count: u32,
    /// Slots parsed from the baked sidecar. Decode fallback assets are
    /// diffuse-only, matching their runtime PNG upload.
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
    /// Upload one asset's frame arrays. The asset reference, never a collection
    /// id, selects this path: collection ids encode draw contracts and are not
    /// filesystem references.
    pub(super) fn upload_sprite_asset(
        device: &GpuDevice,
        queue: &dyn crate::render::queue_writes::QueueWrites,
        asset: &str,
        texture_root: &Path,
        prm_cache_root: &Path,
        baked_sidecar_eligible: bool,
    ) -> Option<SpriteAssetResources> {
        let collection_frame_count =
            collection_frame_paths(texture_root, asset, SpriteSlot::Diffuse).len();
        let limits = device.limits();
        let sprite_texture_limits = SpriteTextureLimits {
            max_texture_array_layers: limits.max_texture_array_layers,
            max_texture_dimension_2d: limits.max_texture_dimension_2d,
        };
        let baked_sprite =
            should_attempt_baked_sprite_load(baked_sidecar_eligible, asset, collection_frame_count)
                .then(|| {
                    load_baked_sprite_array(
                        texture_root,
                        prm_cache_root,
                        asset,
                        collection_frame_count,
                        sprite_texture_limits,
                    )
                    .map(|(header, slots, plan)| (header, slots, plan, collection_frame_count))
                })
                .flatten();
        if let Some((header, slots, baked_plan, collection_frame_count)) = baked_sprite {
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
                frame_count: collection_frame_count as u32,
                slot_mask: header.slot_mask,
                baked_lod_max_clamp: Some(baked_plan.lod_max_clamp),
            });
        }

        // A cache miss, malformed sidecar, or direct PNG reference reaches the
        // unchanged decoded-frame array upload below. Keep this after the baked
        // branch so a valid sidecar never pays the PNG pixel-decode cost.
        let frames = postretro_render_cpu::smoke::load_sprite_frames(texture_root, asset)
            .unwrap_or_default();
        let max_texture_array_layers = limits.max_texture_array_layers;
        let Some(plan) = plan_sprite_array(
            &frames,
            max_texture_array_layers,
            limits.max_texture_dimension_2d,
        ) else {
            log::warn!("[Smoke] Asset '{asset}' had no usable normalized frame array");
            return None;
        };
        match plan.fallback {
            Some(SpriteArrayFallback::FrameLayerLimit) => {
                log_sprite_frame_count_past_device_limit(
                    asset,
                    plan.requested_frame_count,
                    max_texture_array_layers,
                );
                device.withhold("sprite animation frames");
            }
            Some(SpriteArrayFallback::InvalidInput) => {
                warn_sprite_array_invalid_input(asset);
                let edge = limits.max_texture_dimension_2d;
                if frames
                    .iter()
                    .any(|frame| frame.width > edge || frame.height > edge)
                {
                    log::error!(
                        "[Smoke] Asset '{asset}' is wider or taller than device maxTextureDimension2D {edge}; it draws as plain white"
                    );
                    device.withhold("sprite images");
                }
            }
            None => {}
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
        let fallback_pixel = [255u8; 4];
        let upload_layer = |layer: u32, data: &[u8]| {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &diffuse_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                data,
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
        };
        if plan.fallback == Some(SpriteArrayFallback::InvalidInput) {
            upload_layer(0, &fallback_pixel);
        } else {
            for (layer, frame) in frames.iter().enumerate() {
                upload_layer(layer as u32, &frame.data);
            }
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
            frame_count,
            slot_mask: PrmSlots::DIFFUSE,
            baked_lod_max_clamp: None,
        })
    }
}
