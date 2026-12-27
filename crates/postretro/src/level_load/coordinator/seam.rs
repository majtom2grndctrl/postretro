//! A load through a seam in prep: its window read as soon as the level is
//! assembled, so its first pools take the window's size, then its price once
//! every part that tells it exists.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows)

use std::collections::HashMap;
use std::sync::Arc;

use postretro_level_format::level_load_cost::ModelLoad;
use postretro_level_format::pool_window_cost::WindowedLightmapPools;
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::lightmap_family::LightmapFamilyPlan;
use postretro_render_cpu::lightmap_pool::{PerPool, StaticPool};
use postretro_render_cpu::seam_window::SeamWindow;
use postretro_render_cpu::sh_residency::WholeShPool;

use super::{ModelPart, PrepKind, PrepShared, PrepState, Product};
use crate::level_load::seam_load::{SeamLoad, SeamLoadParts, price_seam_load};

/// What the price of a load through a seam waits for. All empty in any other
/// load.
#[derive(Default)]
pub(super) struct SeamPrep {
    window: Option<SeamWindow>,
    /// The window's lightmap layers, kept once the price took the window.
    first_layers: Option<PerPool<u32>>,
    sh: Option<WholeShPool>,
    lightmap: Option<Option<WindowedLightmapPools>>,
    draws_fluid: Option<bool>,
    models: HashMap<String, ModelLoad>,
    load: Option<Arc<SeamLoad>>,
}

impl SeamPrep {
    pub(super) fn first_layers(&self) -> Option<PerPool<u32>> {
        self.first_layers
    }

    pub(super) fn note_lightmap(&mut self, plan: &LightmapFamilyPlan) {
        self.lightmap = Some(match &plan.static_pool {
            StaticPool::Streaming(pools) => Some(pools.sizing),
            StaticPool::Absent
            | StaticPool::Empty
            | StaticPool::Rejected
            | StaticPool::Blocks(_) => None,
        });
    }

    pub(super) fn note_fluid(&mut self, drawn: bool) {
        self.draws_fluid = Some(drawn);
    }

    pub(super) fn note_model(&mut self, handle: &str, load: Option<ModelLoad>) {
        if let Some(load) = load {
            self.models.insert(handle.to_owned(), load);
        }
    }

    pub(super) fn set_load(&mut self, load: SeamLoad) {
        self.load = Some(Arc::new(load));
    }

    fn take_parts(&mut self, handles: &[String]) -> Option<SeamLoadParts> {
        if self.lightmap.is_none() || self.draws_fluid.is_none() {
            return None;
        }
        Some(SeamLoadParts {
            window: self.window.take()?,
            sh: self.sh.take(),
            lightmap: self.lightmap.take()?,
            draws_fluid: self.draws_fluid.take()?,
            handles: handles.to_vec(),
            models: std::mem::take(&mut self.models),
        })
    }
}

/// What the device uploads for a model prep read: nothing for one it holds.
pub(super) fn uploaded_model(part: Option<&ModelPart>) -> Option<ModelLoad> {
    match part? {
        ModelPart::Upload { model, .. } => Some(postretro_model::load_cost::model_load(model)),
        ModelPart::Cached(_) => Some(ModelLoad::default()),
    }
}

impl PrepShared {
    /// Read the window, before anything sizes the level's pools. Does nothing
    /// for a load through no seam.
    pub(super) fn read_seam_window(&self, state: &mut PrepState, world: &LevelWorld) {
        let Some(seam) = &self.inputs.through_seam else {
            return;
        };
        let Some(window) = SeamWindow::of_level(world, seam) else {
            state.seam.set_load(SeamLoad::NoWindow);
            self.finish_kind(state, PrepKind::SeamPrice);
            return;
        };
        if let Some(Some(plan)) = &mut state.sh_residency {
            plan.first_pool_bound = Some(window.pools.sh.clone());
            state.seam.sh = Some(plan.whole_pool());
        }
        state.seam.first_layers = Some(window.pools.lightmap);
        state.seam.window = Some(window);
    }

    /// Price the load once its window, its pools' sizing and every model are
    /// known. Reads what prep parsed and nothing uploaded: the build's textures
    /// and models wait for the price. Does nothing for a load through no seam.
    pub(super) fn price_seam_load(self: &Arc<Self>, state: &mut PrepState) {
        if self.inputs.through_seam.is_none() || !state.models.iter().all(Option::is_some) {
            return;
        }
        let (Some(handles), Some(world)) = (&state.predicted_models, state.world.clone()) else {
            return;
        };
        let Some(parts) = state.seam.take_parts(handles) else {
            return;
        };
        self.spawn(state, PrepKind::SeamPrice, move |shared| {
            price_seam_load(&world, parts, &shared.inputs.prm_cache_root)
                .map(|load| Product::SeamLoad(Box::new(load)))
        });
    }

    /// What a load through a seam told of itself, once it has.
    pub(in crate::level_load) fn seam_load(&self) -> Option<Arc<SeamLoad>> {
        self.lock().seam.load.clone()
    }
}
