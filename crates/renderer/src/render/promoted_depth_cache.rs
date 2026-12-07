// Renderer-owned promoted-shadow depth-cache planning and reuse state.
// See: context/lib/rendering_pipeline.md §4
use super::renderer_types::{
    MAX_PROMOTED_CUBE, MAX_PROMOTED_SPOT, PromotedBakedLightRecord, PromotedBakedLightSource,
    PromotedShadowPoolKind,
};
use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuDevice, GpuTexture};

use crate::lighting::cube_shadow::{CUBE_FACE_RESOLUTION, CUBE_FACES};
use crate::lighting::spot_shadow::SHADOW_DEPTH_FORMAT;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CacheKey {
    global_light_index: u32,
    slot: u32,
    source: PromotedBakedLightSource,
}

impl CacheKey {
    fn from_record(record: &PromotedBakedLightRecord) -> Self {
        Self {
            global_light_index: record.global_light_index,
            slot: record.slot,
            source: record.source,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct LayerState {
    key: Option<CacheKey>,
    warm: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PromotedSpotCachePlan {
    pub slot: u32,
    pub cache_layer: u32,
    pub needs_world_render: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct PromotedCubeCachePlan {
    pub slot: u32,
    pub cache_layer_base: u32,
    pub needs_world_render: bool,
}

impl PromotedCubeCachePlan {
    pub fn cache_layer(self, face: usize) -> u32 {
        self.cache_layer_base + face as u32
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct PromotedDepthCacheCounters {
    pub promoted_count: u32,
    pub cached_world_render_skips: u32,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct PromotedDepthCacheFramePlan {
    pub spot: Vec<PromotedSpotCachePlan>,
    pub cube: Vec<PromotedCubeCachePlan>,
    pub counters: PromotedDepthCacheCounters,
}

impl PromotedDepthCacheFramePlan {
    pub fn spot_for_slot(&self, slot: u32) -> Option<PromotedSpotCachePlan> {
        self.spot.iter().copied().find(|plan| plan.slot == slot)
    }

    pub fn cube_for_slot(&self, slot: u32) -> Option<PromotedCubeCachePlan> {
        self.cube.iter().copied().find(|plan| plan.slot == slot)
    }
}

/// The promoted world-depth cache's textures at one spot resolution: spot
/// layers at the tier's resolution and cube faces at the fixed cube one.
/// Shared through `Arc` by every level set built at that tier
/// (`shadow_tier.rs`). The tracked textures are held beside their views so
/// their ledger rows live as long as the views keep the memory.
pub(super) struct PromotedDepthTextures {
    _textures: [GpuTexture; 2],
    spot_views: Vec<wgpu::TextureView>,
    spot_sampled_view: wgpu::TextureView,
    cube_face_views: Vec<wgpu::TextureView>,
    cube_sampled_view: Option<wgpu::TextureView>,
}

/// The active level's promoted cache: its tier's shared textures and which
/// layer holds which light's warm world depth. Built fresh when a set is
/// published, so no warm layer survives a level boundary.
pub(super) struct PromotedDepthCache {
    textures: std::sync::Arc<PromotedDepthTextures>,
    spot_layers: Vec<LayerState>,
    cube_layers: Vec<LayerState>,
}

impl PromotedDepthTextures {
    pub fn new(
        device: &GpuDevice,
        cube_array_supported: bool,
        spot_shadow_map_resolution: u32,
    ) -> Self {
        let spot_texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Promoted Spot World Depth Cache"),
            size: wgpu::Extent3d {
                width: spot_shadow_map_resolution,
                height: spot_shadow_map_resolution,
                depth_or_array_layers: MAX_PROMOTED_SPOT as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SHADOW_DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let spot_views = (0..MAX_PROMOTED_SPOT)
            .map(|layer| {
                spot_texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some(&format!("Promoted Spot Cache View {layer}")),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer as u32,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let spot_sampled_view = spot_texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Promoted Spot Cache Sampled Array View"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            base_array_layer: 0,
            array_layer_count: Some(MAX_PROMOTED_SPOT as u32),
            ..Default::default()
        });

        let cube_layer_count = (MAX_PROMOTED_CUBE * CUBE_FACES) as u32;
        let cube_texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Promoted Cube World Depth Cache"),
            size: wgpu::Extent3d {
                width: CUBE_FACE_RESOLUTION,
                height: CUBE_FACE_RESOLUTION,
                depth_or_array_layers: cube_layer_count,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SHADOW_DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let cube_face_views = (0..cube_layer_count)
            .map(|layer| {
                cube_texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some(&format!("Promoted Cube Cache Face View {layer}")),
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let cube_sampled_view = cube_array_supported.then(|| {
            cube_texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("Promoted Cube Cache Sampled Cube Array View"),
                dimension: Some(wgpu::TextureViewDimension::CubeArray),
                base_array_layer: 0,
                array_layer_count: Some(cube_layer_count),
                ..Default::default()
            })
        });

        Self {
            _textures: [spot_texture, cube_texture],
            spot_views,
            spot_sampled_view,
            cube_face_views,
            cube_sampled_view,
        }
    }

    pub fn spot_sampled_view(&self) -> &wgpu::TextureView {
        &self.spot_sampled_view
    }

    pub fn cube_sampled_view(&self) -> Option<&wgpu::TextureView> {
        self.cube_sampled_view.as_ref()
    }
}

impl PromotedDepthCache {
    /// The cache over a tier's shared textures, every layer cold. Creates
    /// nothing.
    pub fn over(textures: std::sync::Arc<PromotedDepthTextures>) -> Self {
        Self {
            textures,
            spot_layers: vec![LayerState::default(); MAX_PROMOTED_SPOT],
            cube_layers: vec![LayerState::default(); MAX_PROMOTED_CUBE],
        }
    }

    pub fn reset_level(&mut self) {
        clear_layers(&mut self.spot_layers);
        clear_layers(&mut self.cube_layers);
    }

    pub fn plan_frame(
        &mut self,
        records: &[PromotedBakedLightRecord],
    ) -> PromotedDepthCacheFramePlan {
        plan_frame_with_layers(&mut self.spot_layers, &mut self.cube_layers, records)
    }

    pub fn mark_spot_world_rendered(&mut self, plan: PromotedSpotCachePlan) {
        if let Some(layer) = self.spot_layers.get_mut(plan.cache_layer as usize) {
            layer.warm = true;
        }
    }

    pub fn mark_cube_world_rendered(&mut self, plan: PromotedCubeCachePlan) {
        let layer = plan.cache_layer_base as usize / CUBE_FACES;
        if let Some(layer) = self.cube_layers.get_mut(layer) {
            layer.warm = true;
        }
    }

    pub fn spot_view(&self, plan: PromotedSpotCachePlan) -> &wgpu::TextureView {
        &self.textures.spot_views[plan.cache_layer as usize]
    }

    pub fn cube_face_view(&self, plan: PromotedCubeCachePlan, face: usize) -> &wgpu::TextureView {
        &self.textures.cube_face_views[plan.cache_layer(face) as usize]
    }
}

fn clear_layers(layers: &mut [LayerState]) {
    for layer in layers {
        *layer = LayerState::default();
    }
}

fn retain_active_layers(layers: &mut [LayerState], active_keys: &[CacheKey]) {
    for layer in layers {
        if let Some(key) = layer.key
            && !active_keys.contains(&key)
        {
            *layer = LayerState::default();
        }
    }
}

fn assign_layer(layers: &mut [LayerState], key: CacheKey) -> Option<usize> {
    if let Some((idx, _)) = layers
        .iter()
        .enumerate()
        .find(|(_, layer)| layer.key == Some(key))
    {
        return Some(idx);
    }
    let (idx, layer) = layers
        .iter_mut()
        .enumerate()
        .find(|(_, layer)| layer.key.is_none())?;
    layer.key = Some(key);
    layer.warm = false;
    Some(idx)
}

fn plan_frame_with_layers(
    spot_layers: &mut [LayerState],
    cube_layers: &mut [LayerState],
    records: &[PromotedBakedLightRecord],
) -> PromotedDepthCacheFramePlan {
    let spot_keys: Vec<CacheKey> = records
        .iter()
        .filter(|record| record.pool_kind == PromotedShadowPoolKind::Spot)
        .map(CacheKey::from_record)
        .collect();
    let cube_keys: Vec<CacheKey> = records
        .iter()
        .filter(|record| record.pool_kind == PromotedShadowPoolKind::Cube)
        .map(CacheKey::from_record)
        .collect();
    retain_active_layers(spot_layers, &spot_keys);
    retain_active_layers(cube_layers, &cube_keys);

    let mut plan = PromotedDepthCacheFramePlan::default();
    plan.counters.promoted_count = records.len() as u32;

    for record in records {
        let key = CacheKey::from_record(record);
        match record.pool_kind {
            PromotedShadowPoolKind::Spot => {
                if let Some(layer) = assign_layer(spot_layers, key) {
                    let warm = spot_layers[layer].warm;
                    if warm {
                        plan.counters.cached_world_render_skips += 1;
                    }
                    plan.spot.push(PromotedSpotCachePlan {
                        slot: record.slot,
                        cache_layer: layer as u32,
                        needs_world_render: !warm,
                    });
                }
            }
            PromotedShadowPoolKind::Cube => {
                if let Some(layer) = assign_layer(cube_layers, key) {
                    let warm = cube_layers[layer].warm;
                    if warm {
                        plan.counters.cached_world_render_skips += CUBE_FACES as u32;
                    }
                    plan.cube.push(PromotedCubeCachePlan {
                        slot: record.slot,
                        cache_layer_base: (layer * CUBE_FACES) as u32,
                        needs_world_render: !warm,
                    });
                }
            }
        }
    }

    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(
        selection_index: u32,
        pool_kind: PromotedShadowPoolKind,
        slot: u32,
    ) -> PromotedBakedLightRecord {
        PromotedBakedLightRecord {
            global_light_index: selection_index + 100,
            pool_kind,
            slot,
            weight: 1.0,
            source: PromotedBakedLightSource::SelectedStatic { selection_index },
        }
    }

    fn animated_record(
        animated_baked_index: u32,
        pool_kind: PromotedShadowPoolKind,
        slot: u32,
    ) -> PromotedBakedLightRecord {
        PromotedBakedLightRecord {
            global_light_index: animated_baked_index + 100,
            pool_kind,
            slot,
            weight: 1.0,
            source: PromotedBakedLightSource::AnimatedBaked {
                animated_baked_index,
            },
        }
    }

    fn cache_without_gpu() -> (Vec<LayerState>, Vec<LayerState>) {
        (
            vec![LayerState::default(); MAX_PROMOTED_SPOT],
            vec![LayerState::default(); MAX_PROMOTED_CUBE],
        )
    }

    #[test]
    fn cache_budget_matches_promoted_budget_not_pool_size() {
        assert_eq!(MAX_PROMOTED_SPOT, 8);
        assert_eq!(MAX_PROMOTED_CUBE * CUBE_FACES, 12);
    }

    #[test]
    fn cache_source_does_not_request_copy_source_usage() {
        let src = include_str!("promoted_depth_cache.rs");
        assert!(
            !src.contains(concat!("COPY", "_SRC")),
            "the promoted world-depth cache is sampled directly, never copied into a pool slot"
        );
    }

    fn spot_draws_world(plan: &PromotedDepthCacheFramePlan, slot: u32) -> bool {
        crate::render::shadow_world_draws::classify_spot(
            slot,
            plan,
            &crate::render::dynamic_depth_cache::DynamicDepthCachePlan::default(),
        )
        .draws_world()
    }

    #[test]
    fn warm_promoted_spot_skips_world_render_and_reach() {
        let (mut spot_layers, mut cube_layers) = cache_without_gpu();
        let records = [record(0, PromotedShadowPoolKind::Spot, 7)];

        let mut first = plan_with_layers(&mut spot_layers, &mut cube_layers, &records);
        assert!(first.spot[0].needs_world_render);
        spot_layers[first.spot[0].cache_layer as usize].warm = true;

        let second = plan_with_layers(&mut spot_layers, &mut cube_layers, &records);
        assert!(!second.spot[0].needs_world_render);
        assert!(!spot_draws_world(&second, 7));
        assert_eq!(second.counters.cached_world_render_skips, 1);

        first.spot.clear();
    }

    #[test]
    fn cube_warm_skip_counts_each_face() {
        let (mut spot_layers, mut cube_layers) = cache_without_gpu();
        let records = [record(1, PromotedShadowPoolKind::Cube, 2)];

        let first = plan_with_layers(&mut spot_layers, &mut cube_layers, &records);
        cube_layers[first.cube[0].cache_layer_base as usize / CUBE_FACES].warm = true;

        let second = plan_with_layers(&mut spot_layers, &mut cube_layers, &records);
        assert!(!second.cube[0].needs_world_render);
        assert!(
            !crate::render::shadow_world_draws::classify_cube(
                2,
                &second,
                &crate::render::dynamic_depth_cache::DynamicDepthCachePlan::default(),
            )
            .draws_world()
        );
        assert_eq!(second.counters.cached_world_render_skips, CUBE_FACES as u32);
    }

    #[test]
    fn slot_reassignment_invalidates_cache_layer() {
        let (mut spot_layers, mut cube_layers) = cache_without_gpu();
        let records = [record(0, PromotedShadowPoolKind::Spot, 3)];
        let first = plan_with_layers(&mut spot_layers, &mut cube_layers, &records);
        spot_layers[first.spot[0].cache_layer as usize].warm = true;

        let reassigned = [record(0, PromotedShadowPoolKind::Spot, 4)];
        let second = plan_with_layers(&mut spot_layers, &mut cube_layers, &reassigned);
        assert!(second.spot[0].needs_world_render);
        assert!(spot_draws_world(&second, 4));
    }

    #[test]
    fn animated_baked_record_reuses_static_world_depth_and_refreshes_entities() {
        let (mut spot_layers, mut cube_layers) = cache_without_gpu();
        let records = [animated_record(4, PromotedShadowPoolKind::Spot, 2)];

        // Assignment is cold, so the world cache fill must precede the
        // entity-only live-pool pass that the forward receiver will sample.
        let first = plan_with_layers(&mut spot_layers, &mut cube_layers, &records);
        assert!(first.spot[0].needs_world_render);
        spot_layers[first.spot[0].cache_layer as usize].warm = true;

        // The same raw AnimatedBakedLights record remains warm on the next
        // frame: static world reach/render is skipped while the depth pass still
        // runs its per-frame entity branch for the occupied slot.
        let second = plan_with_layers(&mut spot_layers, &mut cube_layers, &records);
        assert!(!second.spot[0].needs_world_render);
        assert!(!spot_draws_world(&second, 2));
        assert_eq!(second.counters.cached_world_render_skips, 1);
    }

    #[test]
    fn animated_receiver_despawn_releases_its_cache_layer() {
        let (mut spot_layers, mut cube_layers) = cache_without_gpu();
        let records = [animated_record(2, PromotedShadowPoolKind::Spot, 4)];
        let first = plan_with_layers(&mut spot_layers, &mut cube_layers, &records);
        spot_layers[first.spot[0].cache_layer as usize].warm = true;

        // When the receiver disappears, its record vanishes from the cache
        // plan. Reusing that same raw index later must be a cold fill,
        // proving the prior layer did not remain live behind a stale weight.
        let empty = plan_with_layers(&mut spot_layers, &mut cube_layers, &[]);
        assert!(empty.spot.is_empty());
        let respawned = plan_with_layers(&mut spot_layers, &mut cube_layers, &records);
        assert!(respawned.spot[0].needs_world_render);
    }

    fn plan_with_layers(
        spot_layers: &mut [LayerState],
        cube_layers: &mut [LayerState],
        records: &[PromotedBakedLightRecord],
    ) -> PromotedDepthCacheFramePlan {
        plan_frame_with_layers(spot_layers, cube_layers, records)
    }
}
