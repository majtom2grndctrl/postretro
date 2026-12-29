// Shadow tiers: the spot pool and the promoted and dynamic world-depth cache
// textures coupled to one spot shadow resolution, shared by every level set
// built at it, and the registry from resolution to a live tier.
// See: context/plans/done/level-load-pipeline/index.md (Per-load renderer resources) · context/lib/rendering_pipeline.md §4

use crate::render::GpuDevice;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, Weak};

use super::LevelGeometry;
use super::dynamic_depth_cache::{
    DynamicCacheAllocation, DynamicCacheTexture, DynamicCacheTextures,
};
use super::promoted_depth_cache::PromotedDepthTextures;
use super::renderer_lighting::animated_baked_shadow_candidates_with_direct_delta;
use super::texture_bytes::texture_bytes;
use crate::lighting::spot_shadow::{DEFAULT_SPOT_SHADOW_SLOTS, SpotShadowTextures};

/// The world-depth caches a level's lights ask of its shadow tier.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(in crate::render) struct ShadowCaches {
    /// The level has a promoted source: selected-static and section-45
    /// animated candidates share the fixed-projection cache.
    pub(in crate::render) promoted: bool,
    pub(in crate::render) dynamic: DynamicCacheAllocation,
}

impl ShadowCaches {
    pub(in crate::render) fn of_level(
        geometry: &LevelGeometry<'_>,
        cube_array_supported: bool,
    ) -> Self {
        let promotes_animated = || {
            let (descriptors, affinity) = geometry.animated_baked_roster();
            let candidates = animated_baked_shadow_candidates_with_direct_delta(
                geometry.lights,
                geometry.light_influences,
                descriptors,
                affinity,
            );
            !candidates.is_empty()
        };
        Self {
            promoted: !geometry.entity_shadow_lights.is_empty() || promotes_animated(),
            dynamic: DynamicCacheAllocation::for_lights(geometry.lights, cube_array_supported),
        }
    }

    fn without(self, made: Self) -> Self {
        Self {
            promoted: self.promoted && !made.promoted,
            dynamic: DynamicCacheAllocation {
                spot: self.dynamic.spot && !made.dynamic.spot,
                cube: self.dynamic.cube && !made.dynamic.cube,
            },
        }
    }

    /// Their bytes at one spot resolution, from the maps they are made of.
    fn bytes(self, resolution: u32) -> u64 {
        let promoted = self
            .promoted
            .then(|| PromotedDepthTextures::maps(resolution));
        let spot = self.dynamic.spot;
        let spot = spot.then(|| DynamicCacheTexture::spot_maps(resolution));
        let cube = self.dynamic.cube.then(DynamicCacheTexture::cube_maps);
        let maps = promoted.into_iter().flatten().chain(spot).chain(cube);
        maps.map(|maps| texture_bytes(&maps).bytes).sum()
    }
}

/// Every GPU texture coupled to one spot shadow resolution: the live spot
/// pool's, and the promoted and dynamic world-depth caches', each cache
/// allocated the first time a set at this tier needs it. A named exception
/// to per-load ownership: level sets at one tier share it through `Arc`, it
/// outlives a release while any set (or the active pool) still holds it, and
/// a set at another tier builds its own, so a resident level's lights keep
/// sampling theirs.
pub(in crate::render) struct ShadowTier {
    pub(in crate::render) spot: Arc<SpotShadowTextures>,
    promoted: OnceLock<Arc<PromotedDepthTextures>>,
    dynamic_spot: OnceLock<Arc<DynamicCacheTexture>>,
    dynamic_cube: OnceLock<Arc<DynamicCacheTexture>>,
}

impl ShadowTier {
    pub(in crate::render) fn new(device: &GpuDevice, resolution: u32) -> Self {
        Self::with_spot_slots(device, resolution, DEFAULT_SPOT_SHADOW_SLOTS)
    }

    /// [`Self::new`] with the spot pool's slot count named.
    pub(in crate::render) fn with_spot_slots(
        device: &GpuDevice,
        resolution: u32,
        spot_slots: usize,
    ) -> Self {
        // The tier outlives any one set, so it reads under the device whatever
        // lifetime its caller has open. Claimed here because the main-thread
        // install builds a tier at a new resolution with no scope open.
        let _claim = postretro_memory::scope(
            postretro_memory::Family::Shadows,
            postretro_memory::Lifetime::Device,
        );
        Self {
            spot: Arc::new(SpotShadowTextures::new(device, resolution, spot_slots)),
            promoted: OnceLock::new(),
            dynamic_spot: OnceLock::new(),
            dynamic_cube: OnceLock::new(),
        }
    }

    /// The bytes of the maps a new tier at `resolution` makes, for a level that
    /// asks for `caches`.
    pub(in crate::render) fn bytes_of_new(resolution: u32, caches: ShadowCaches) -> u64 {
        let pool = SpotShadowTextures::maps(resolution, DEFAULT_SPOT_SHADOW_SLOTS);
        texture_bytes(&pool).bytes + caches.bytes(resolution)
    }

    /// The bytes of those of `caches` this tier does not hold yet.
    pub(in crate::render) fn bytes_to_make(&self, caches: ShadowCaches) -> u64 {
        let made = ShadowCaches {
            promoted: self.promoted.get().is_some(),
            dynamic: DynamicCacheAllocation {
                spot: self.dynamic_spot.get().is_some(),
                cube: self.dynamic_cube.get().is_some(),
            },
        };
        caches.without(made).bytes(self.resolution())
    }

    pub(in crate::render) fn resolution(&self) -> u32 {
        self.spot.resolution
    }

    /// The tier's promoted world-depth cache textures, created on first use.
    pub(in crate::render) fn promoted(
        &self,
        device: &GpuDevice,
        cube_array_supported: bool,
    ) -> Arc<PromotedDepthTextures> {
        self.promoted
            .get_or_init(|| {
                Arc::new(PromotedDepthTextures::new(
                    device,
                    cube_array_supported,
                    self.resolution(),
                ))
            })
            .clone()
    }

    /// The dynamic world-depth cache textures `allocation` asks for, each
    /// created on first use at this tier.
    pub(in crate::render) fn dynamic(
        &self,
        device: &GpuDevice,
        allocation: DynamicCacheAllocation,
    ) -> DynamicCacheTextures {
        DynamicCacheTextures {
            spot: allocation.spot.then(|| {
                self.dynamic_spot
                    .get_or_init(|| {
                        let maps = DynamicCacheTexture::spot_maps(self.resolution());
                        Arc::new(DynamicCacheTexture::new(device, &maps))
                    })
                    .clone()
            }),
            cube: allocation.cube.then(|| {
                self.dynamic_cube
                    .get_or_init(|| {
                        let maps = DynamicCacheTexture::cube_maps();
                        Arc::new(DynamicCacheTexture::new(device, &maps))
                    })
                    .clone()
            }),
        }
    }
}

/// Resolution → weak handle to the tier built at it. A lookup at a
/// resolution whose tier is still held anywhere reuses it; otherwise it
/// builds a fresh one. Holds no tier alive itself.
pub(in crate::render) struct TierRegistry<T> {
    live: HashMap<u32, Weak<T>>,
}

impl<T> Default for TierRegistry<T> {
    fn default() -> Self {
        Self {
            live: HashMap::new(),
        }
    }
}

impl<T> TierRegistry<T> {
    /// The live tier at `resolution`, else a new one from `build`.
    pub(in crate::render) fn get_or_build(
        &mut self,
        resolution: u32,
        build: impl FnOnce() -> T,
    ) -> Arc<T> {
        self.live.retain(|_, tier| tier.strong_count() > 0);
        if let Some(tier) = self.live.get(&resolution).and_then(Weak::upgrade) {
            return tier;
        }
        let tier = Arc::new(build());
        self.live.insert(resolution, Arc::downgrade(&tier));
        tier
    }

    /// Record a tier built outside [`Self::get_or_build`] (the full-init pool).
    pub(in crate::render) fn register(&mut self, resolution: u32, tier: &Arc<T>) {
        self.live.insert(resolution, Arc::downgrade(tier));
    }

    /// The live tier at `resolution`, if anything still holds one.
    pub(in crate::render) fn live(&self, resolution: u32) -> Option<Arc<T>> {
        self.live.get(&resolution).and_then(Weak::upgrade)
    }

    /// Record a tier an off-main build created, unless a live tier at its
    /// resolution is already registered: that one stays, and `tier` stays
    /// private to the set that built it.
    pub(in crate::render) fn register_if_vacant(&mut self, resolution: u32, tier: &Arc<T>) {
        if self.live(resolution).is_none() {
            self.register(resolution, tier);
        }
    }
}
