// Planar routing: the planar layer, its group 5, and each fluid draw's split by plane identity.
// See: context/lib/rendering_pipeline.md §7.3a

use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuDevice, GpuTexture};
use postretro_render_cpu::fluid_surface::FluidMaterialRange;
#[cfg(test)]
pub(super) use postretro_render_cpu::fluid_surface::prepared::split_planar_ranges;
pub(super) use postretro_render_cpu::fluid_surface::prepared::{PlanarIndexRange, same_plane};
use postretro_render_cpu::fluid_surface::reflection_style::FluidReflectionStyle;
#[cfg(test)]
use postretro_render_cpu::planar_reflection::PLANE_HEIGHT_TOLERANCE;
use postretro_render_cpu::planar_reflection::{PlanarCandidates, planar_preset};

use super::*;
use crate::render::planar_reflection::PLANAR_LAYER_FORMAT;

/// Whether `volumes` hold a candidate plane by the selection's install rule:
/// [`PlanarCandidates::from_volumes`] over every volume, so probe-bound flat
/// faces grouped by height, planes under the area floor dropped. A level of
/// puddles alone has none. The renderer cannot see fluid reflectivity, so it
/// counts every volume; the app's verdict, which can, narrows it
/// ([`FluidSurfacePass::set_planar_app_candidate`]). Install-time.
pub(super) fn has_candidate_plane(
    volumes: &[EnvironmentVolumeRecord],
    probes: Option<&ReflectionProbesSection>,
) -> bool {
    let every_volume: Vec<u32> = (0..volumes.len() as u32).collect();
    !PlanarCandidates::from_volumes(volumes, &every_volume, probes)
        .planes
        .is_empty()
}

/// Which group-5 bind group a pass currently holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoundSceneInputs {
    Ssr,
    Planar,
}

/// The planar layer at its extent, with its own depth: as the SSR target's,
/// the depth orders fluid against fluid, nearest wins, and scene depth never
/// occludes.
pub(super) struct PlanarLayer {
    /// Held beside `view` so the ledger row lives as long as the view keeps
    /// the texture's memory.
    _texture: GpuTexture,
    view: wgpu::TextureView,
    /// Held beside `depth_view`, as `_texture` is.
    _depth: GpuTexture,
    depth_view: wgpu::TextureView,
    extent: (u32, u32),
}

impl PlanarLayer {
    fn new(device: &GpuDevice, extent: (u32, u32)) -> Self {
        // Claimed here, not by the callers: a resize or tier change opens
        // only the active set's lifetime.
        let _claim = postretro_memory::family(postretro_memory::Family::Fluid);
        let size = wgpu::Extent3d {
            width: extent.0,
            height: extent.1,
            depth_or_array_layers: 1,
        };
        let copy = if cfg!(test) {
            wgpu::TextureUsages::COPY_SRC
        } else {
            wgpu::TextureUsages::empty()
        };
        let texture = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Planar Reflection Layer"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PLANAR_LAYER_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | copy,
            view_formats: &[],
        });
        let depth = device.new_texture(&wgpu::TextureDescriptor {
            label: Some("Planar Reflection Layer Depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            _texture: texture,
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            _depth: depth,
            extent,
        }
    }
}

/// The planar layer and the group 5 over it. Both exist only while a level
/// with a candidate plane is installed at a planar tier; `route` is the plane
/// the planar pass wrote this frame, which selected-plane draws read.
#[derive(Default)]
pub(super) struct PlanarRouting {
    layer: Option<PlanarLayer>,
    /// A second `FluidSceneInputs` over the scene depth and the planar layer,
    /// with its own uniform. Its layout's entries equal the SSR group's, so
    /// WebGPU's group equivalence binds it under the fluid pipeline layout.
    group: Option<FluidSceneInputs>,
    route: Option<f32>,
    /// The main group's fog weight and style, mirrored so a rebuilt group
    /// starts in step.
    fog_weight: Option<f32>,
    style: Option<FluidReflectionStyle>,
    /// The app's candidate verdict for the installed level, which reads the
    /// fluids' reflectivity: `None` until the app says (capture, renderer
    /// tests), when the install rule alone decides. The app sets it at every
    /// level install, before the fluid install, and at every fluid refresh,
    /// so it outlives the fluid clear.
    app_candidate: Option<bool>,
    #[cfg(test)]
    layer_builds: u32,
    /// The reflection passes' draws since tests last took them, by pass and
    /// index range.
    #[cfg(test)]
    reflection_draws: std::cell::RefCell<Vec<(&'static str, std::ops::Range<u32>)>>,
}

/// A level set's planar layer and the group 5 over it, held by the set
/// while another set is active.
#[derive(Default)]
pub(super) struct LentPlanarLayer {
    layer: Option<PlanarLayer>,
    group: Option<FluidSceneInputs>,
}

/// A level set's own planar layer at `extent` and its group 5 over
/// `scene_depth`, built on any thread: a publish lends both, applying the
/// pass's fog weight and style to the group.
pub(super) fn build_lent_planar_layer(
    device: &GpuDevice,
    extent: (u32, u32),
    scene_depth: &wgpu::TextureView,
) -> LentPlanarLayer {
    let layer = PlanarLayer::new(device, extent);
    let mut group = FluidSceneInputs::new(device, scene_depth, &layer.view);
    let scene = scene_depth.texture().size();
    group.set_ssr_scale([
        extent.0 as f32 / scene.width.max(1) as f32,
        extent.1 as f32 / scene.height.max(1) as f32,
    ]);
    LentPlanarLayer {
        layer: Some(layer),
        group: Some(group),
    }
}

impl PlanarRouting {
    pub(super) fn set_fog_weight(&mut self, weight: f32) {
        self.fog_weight = Some(weight);
        if let Some(group) = self.group.as_mut() {
            group.set_fog_weight(weight);
        }
    }

    pub(super) fn set_reflection_style(&mut self, style: FluidReflectionStyle) {
        self.style = Some(style);
        if let Some(group) = self.group.as_mut() {
            group.set_reflection_style(style);
        }
    }
}

impl FluidSurfacePass {
    /// The fluid vertex stream alone (buffer 0: position, normal, UV), as the
    /// planar resolve reads it: no drift, which tilts nothing, and no probe
    /// index, since planar reads no probe resource.
    pub(in crate::render) fn planar_resolve_vertex_stream()
    -> [Option<wgpu::VertexBufferLayout<'static>>; 1] {
        let [vertex, _drift, _probe] = fluid_vertex_buffer_layouts();
        [vertex]
    }

    /// Whether the installed level holds a candidate plane, the plane
    /// selection could pick: the install rule over its volumes
    /// ([`has_candidate_plane`]), narrowed by the app's verdict when it gave
    /// one. Both build from `PlanarCandidates::from_volumes`, and the app's
    /// reflecting volumes are a subset of every volume, so with the app
    /// driving this is the app's candidate exactly.
    pub(in crate::render) fn has_planar_candidate(
        &self,
        installed: Option<&InstalledFluidSurfaces>,
    ) -> bool {
        installed.is_some_and(|installed| installed.planar_candidate)
            && self.planar.app_candidate.unwrap_or(true)
    }

    /// Store the app's candidate verdict; the caller re-keys the layer.
    pub(in crate::render) fn set_planar_app_candidate(&mut self, candidate: bool) {
        self.planar.app_candidate = Some(candidate);
    }

    /// The planar layer's extent; `None` without one.
    pub(in crate::render) fn planar_layer_extent(&self) -> Option<(u32, u32)> {
        self.planar.layer.as_ref().map(|layer| layer.extent)
    }

    /// Take the active set's planar layer and its group 5, building nothing;
    /// the routed plane clears with them.
    pub(super) fn take_planar_layer(&mut self) -> LentPlanarLayer {
        self.planar.route = None;
        LentPlanarLayer {
            layer: self.planar.layer.take(),
            group: self.planar.group.take(),
        }
    }

    /// Bind a just-published set's planar layer and its group 5, building
    /// nothing; the group takes the pass's current fog weight and style.
    pub(super) fn lend_planar_layer(&mut self, lent: LentPlanarLayer) {
        self.planar.route = None;
        self.planar.layer = lent.layer;
        self.planar.group = lent.group;
        if let Some(group) = self.planar.group.as_mut() {
            if let Some(weight) = self.planar.fog_weight {
                group.set_fog_weight(weight);
            }
            if let Some(style) = self.planar.style {
                group.set_reflection_style(style);
            }
        }
    }

    /// Drop the planar layer and its group 5 with no rebuild: a level
    /// release frees them this way.
    pub(in crate::render) fn release_planar_layer(&mut self) {
        self.planar.layer = None;
        self.planar.route = None;
        self.planar.group = None;
    }

    /// Create, resize or release the planar layer to match `wanted`, and
    /// rebuild its group 5 over the scene depth and the new layer; `rebuild`
    /// forces both after the scene targets were recreated. The extent it
    /// already has builds nothing. Never called per frame.
    pub(in crate::render) fn set_planar_layer(
        &mut self,
        device: &GpuDevice,
        wanted: Option<(u32, u32)>,
        rebuild: bool,
    ) {
        if wanted == self.planar_layer_extent() && !rebuild {
            return;
        }
        let released = self.planar.layer.take();
        self.planar.route = None;
        let Some(extent) = wanted else {
            self.planar.group = None;
            return;
        };
        let layer = PlanarLayer::new(device, extent);
        let scene_depth = self.scene_inputs.bound_scene_depth().clone();
        if let Some(group) = self.planar.group.as_mut() {
            group.rebuild(device, &scene_depth, &layer.view);
        } else {
            let mut group = FluidSceneInputs::new(device, &scene_depth, &layer.view);
            if let Some(weight) = self.planar.fog_weight {
                group.set_fog_weight(weight);
            }
            if let Some(style) = self.planar.style {
                group.set_reflection_style(style);
            }
            self.planar.group = Some(group);
        }
        let scene = scene_depth.texture().size();
        if let Some(group) = self.planar.group.as_mut() {
            group.set_ssr_scale([
                extent.0 as f32 / scene.width.max(1) as f32,
                extent.1 as f32 / scene.height.max(1) as f32,
            ]);
        }
        self.planar.layer = Some(layer);
        #[cfg(test)]
        {
            self.planar.layer_builds += 1;
        }
        // The old layer drops only once the group holds the new view, as a
        // superseded SSR target drops only after group 5 holds its successor.
        drop(released);
    }

    /// Set the plane selected-plane draws read this frame: the planar pass
    /// sets it after writing the layer, and clears it when it writes none.
    pub(in crate::render) fn set_planar_route(&mut self, height: Option<f32>) {
        self.planar.route = height.filter(|_| self.planar.group.is_some());
    }

    /// The plane routed this frame at `quality`: none below very high, without
    /// a planar layer, or on a frame the planar pass wrote nothing.
    pub(super) fn planar_route(&self, quality: FluidReflectionQuality) -> Option<f32> {
        self.planar
            .route
            .filter(|_| planar_preset(quality).is_some() && self.planar.group.is_some())
    }

    /// Write the planar group's uniform where it changed.
    pub(in crate::render) fn upload_planar_inputs(
        &mut self,
        queue: &crate::render::uploads::UploadQueue,
    ) {
        if let Some(group) = self.planar.group.as_mut() {
            group.upload(queue);
        }
    }

    /// The planar layer and its depth, while a layer exists.
    pub(in crate::render) fn planar_layer_attachments(
        &self,
    ) -> Option<(&wgpu::TextureView, &wgpu::TextureView)> {
        self.planar
            .layer
            .as_ref()
            .map(|layer| (&layer.view, &layer.depth_view))
    }

    /// One material range of the fluid pass: whole when nothing is routed,
    /// else each run bound to the planar group on the routed plane and to the
    /// SSR group elsewhere, rebinding only where the group changes.
    pub(super) fn draw_routed_range(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        installed: &InstalledFluidSurfaces,
        range: &FluidMaterialRange,
        element: u32,
        route: Option<f32>,
        bound: &mut BoundSceneInputs,
    ) {
        // A non-reflecting draw after a planar run may keep the planar group 5
        // bound: its plain entry reads only the fog weight and scene depth,
        // which both groups hold identically.
        let (Some(height), Some(planar)) = (route, self.planar.group.as_ref()) else {
            pass.draw_indexed(
                range.index_start..range.index_start + range.index_count,
                0,
                element..element + 1,
            );
            return;
        };
        for part in parts_of(installed, range) {
            let wanted = if same_plane(part.height, Some(height)) {
                BoundSceneInputs::Planar
            } else {
                BoundSceneInputs::Ssr
            };
            if *bound != wanted {
                let group = match wanted {
                    BoundSceneInputs::Planar => planar.bind_group(),
                    BoundSceneInputs::Ssr => self.scene_inputs.bind_group(),
                };
                pass.set_bind_group(FLUID_SCENE_INPUTS_GROUP, group, &[]);
                *bound = wanted;
            }
            pass.draw_indexed(part.start..part.start + part.count, 0, element..element + 1);
        }
    }

    /// One material range of the SSR pass: whole when nothing is routed, else
    /// only its runs off the routed plane, contiguous runs merged.
    pub(super) fn draw_ssr_range(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        installed: &InstalledFluidSurfaces,
        range: &FluidMaterialRange,
        element: u32,
        route: Option<f32>,
    ) {
        #[cfg(test)]
        self.planar.reflection_draws.borrow_mut().push((
            "screen-space",
            range.index_start..range.index_start + range.index_count,
        ));
        let Some(height) = route else {
            pass.draw_indexed(
                range.index_start..range.index_start + range.index_count,
                0,
                element..element + 1,
            );
            return;
        };
        let mut run: Option<(u32, u32)> = None;
        for part in parts_of(installed, range) {
            if same_plane(part.height, Some(height)) {
                if let Some((start, end)) = run.take() {
                    pass.draw_indexed(start..end, 0, element..element + 1);
                }
                continue;
            }
            run = match run {
                Some((start, end)) if end == part.start => Some((start, part.start + part.count)),
                Some((start, end)) => {
                    pass.draw_indexed(start..end, 0, element..element + 1);
                    Some((part.start, part.start + part.count))
                }
                None => Some((part.start, part.start + part.count)),
            };
        }
        if let Some((start, end)) = run {
            pass.draw_indexed(start..end, 0, element..element + 1);
        }
    }

    /// Whether draw slot `slot` holds any run off `route`, the SSR pass's
    /// share of it; every slot does when nothing is routed.
    pub(super) fn slot_reflects_off_route(
        &self,
        installed: &InstalledFluidSurfaces,
        slot: u32,
        route: Option<f32>,
    ) -> bool {
        let Some(height) = route else {
            return true;
        };
        installed.volumes[slot as usize]
            .material_ranges
            .iter()
            .any(|range| {
                parts_of(installed, range).any(|part| !same_plane(part.height, Some(height)))
            })
    }

    /// Whether this frame's reflecting draws hold a run on the plane at
    /// `height`: the planar pass writes nothing without one.
    pub(in crate::render) fn has_planar_parts(
        &self,
        installed: Option<&InstalledFluidSurfaces>,
        light_term_mask: LightTermMask,
        quality: FluidReflectionQuality,
        height: f32,
    ) -> bool {
        installed.is_some_and(|installed| {
            installed
                .slots
                .frame_draws(light_term_mask.bits(), quality)
                .filter(|(_, variant)| variant.reflections())
                .any(|(slot, _)| {
                    installed.volumes[slot as usize]
                        .material_ranges
                        .iter()
                        .any(|range| {
                            parts_of(installed, range)
                                .any(|part| same_plane(part.height, Some(height)))
                        })
                })
        })
    }

    /// Draw this frame's reflecting runs on the plane at `height` with the
    /// pipeline and groups the caller set: the planar mask and resolve raster
    /// the selected plane's own fluid geometry, from the fluid vertex stream.
    /// With `materials`, each range binds its world material at
    /// `material_group` from the existing material bind groups, rebinding
    /// only where it changes, as the reflection pass does: the resolve reads
    /// the face texture's texel grid.
    pub(in crate::render) fn record_planar_parts(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        installed: Option<&InstalledFluidSurfaces>,
        light_term_mask: LightTermMask,
        quality: FluidReflectionQuality,
        height: f32,
        materials: Option<(u32, &[GpuMaterial])>,
    ) {
        let Some(installed) = installed else {
            return;
        };
        pass.set_vertex_buffer(0, installed.vertex_buffer.slice(..));
        pass.set_index_buffer(installed.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
        let mut bound_material = None;
        for (slot, variant) in installed.slots.frame_draws(light_term_mask.bits(), quality) {
            if !variant.reflections() {
                continue;
            }
            for range in &installed.volumes[slot as usize].material_ranges {
                if let Some((group, materials)) = materials
                    && bound_material != Some(range.material_index)
                {
                    let material = materials
                        .get(range.material_index)
                        .or_else(|| materials.first())
                        .expect("renderer always keeps a placeholder material bind group");
                    pass.set_bind_group(group, &material.bind_group, &[]);
                    bound_material = Some(range.material_index);
                }
                for part in parts_of(installed, range) {
                    if same_plane(part.height, Some(height)) {
                        pass.draw_indexed(part.start..part.start + part.count, 0, 0..1);
                        #[cfg(test)]
                        self.planar.reflection_draws.borrow_mut().push((
                            if materials.is_some() {
                                "planar resolve"
                            } else {
                                "planar mask"
                            },
                            part.start..part.start + part.count,
                        ));
                    }
                }
            }
        }
    }

    /// The planar layer's view; tests read it back.
    #[cfg(test)]
    pub(crate) fn planar_layer_view(&self) -> Option<&wgpu::TextureView> {
        self.planar.layer.as_ref().map(|layer| &layer.view)
    }

    /// The planar group, when it exists; tests read its uniform.
    #[cfg(test)]
    pub(crate) fn planar_group(&self) -> Option<&FluidSceneInputs> {
        self.planar.group.as_ref()
    }

    /// Planar layer creations since full init.
    #[cfg(test)]
    pub(crate) fn planar_layer_builds(&self) -> u32 {
        self.planar.layer_builds
    }

    /// The reflection passes' draws since the last call, in record order. A
    /// screen-space entry is the whole range offered, before any routing.
    #[cfg(test)]
    pub(crate) fn take_reflection_draws(&self) -> Vec<(&'static str, std::ops::Range<u32>)> {
        self.planar.reflection_draws.take()
    }
}

/// The runs of `range`, in index order, each cut to it. Runs never cross a
/// volume's material range, but one plane's share of that range can start or
/// end inside a run.
fn parts_of<'a>(
    installed: &'a InstalledFluidSurfaces,
    range: &FluidMaterialRange,
) -> impl Iterator<Item = PlanarIndexRange> + use<'a> {
    let start = range.index_start;
    let end = start + range.index_count;
    cut_parts(&installed.planar_parts, start..end)
}

/// [`parts_of`] over the installed runs: ascending, none overlapping.
fn cut_parts(
    parts: &[PlanarIndexRange],
    range: std::ops::Range<u32>,
) -> impl Iterator<Item = PlanarIndexRange> + '_ {
    let first = parts.partition_point(|part| part.start + part.count <= range.start);
    parts[first..]
        .iter()
        .take_while(move |part| part.start.max(range.start) < range.end)
        .map(move |part| {
            let start = part.start.max(range.start);
            PlanarIndexRange {
                start,
                count: (part.start + part.count).min(range.end) - start,
                ..*part
            }
        })
}

#[cfg(test)]
#[path = "planar_routing_tests.rs"]
mod tests;
