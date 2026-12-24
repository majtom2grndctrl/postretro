//! Level install stages before the world's: identity and parity, segment A,
//! the light bridge. Plus the main-thread oracle, which runs the commit's list
//! around its own renderer stage, compiled for tests only.
//! See: context/lib/boot_sequence.md §3

#[cfg(test)]
use super::lifecycle_commit_run::StageRun;
use super::*;

/// Why a delivered level payload was refused before any install mutation.
/// Routed through `finish_level_failure` like any other failed level load.
/// The main-thread oracle's, so test-only; production loads fail through
/// their stages.
#[cfg(test)]
#[derive(Debug, thiserror::Error)]
pub(crate) enum LevelInstallRejection {
    #[error(transparent)]
    GeometryRange(#[from] render::LevelGeometryRangeError),
    #[error("static collision: {0}")]
    StaticCollision(#[from] crate::collision::CollisionMeshError),
    /// The renderer refused the level's resources: only a streamed-SH
    /// residency plan or first pool generation can. It arrives after identity
    /// and segment A ran, but ends the load through the same route.
    #[error(transparent)]
    RendererInstall(#[from] render::LevelInstallError),
}

impl App {
    pub(super) fn retain_active_level_tags_for_install(&mut self) {
        if let Some(load) = self.level_load.as_ref() {
            self.active_level_tags = load.entry.tags.clone();
            self.active_level_source = Some(level_source_for_load_entry(&load.entry));
            self.active_level_host_named = load.host_named;
        } else {
            self.active_level_tags.clear();
            self.active_level_source = None;
            self.active_level_host_named = false;
        }
    }

    /// Install a delivered level payload on the main thread: GPU texture upload
    /// (from baked `.prm` mip sidecars), UV normalization, GPU geometry upload,
    /// light bridge, collision commit, fog/trigger populate, classname dispatch, data script,
    /// archetype sweep, and `levelLoad` fire. Each stage is recorded into
    /// `self.level_timings` for log line C.
    ///
    /// Texture upload runs before geometry upload: `.prm` slot dimensions
    /// drive UV normalization, so the renderer must have produced
    /// `LoadedTexture`s before the per-leaf texel-space UVs can be converted to
    /// `[0,1]`.
    ///
    /// The main-thread test oracle; production never calls it. Assumes
    /// `self.renderer` is `Some` and `world` is populated. Rejects invalid
    /// indirect index ranges and a static collision mesh parry refuses before
    /// any install mutation.
    // The main-thread oracle, compiled for tests only: production loads
    // commit a bundle instead; the staged-load tests compare the commit
    // against this install.
    #[cfg(test)]
    pub(super) fn install_level_payload(
        &mut self,
        world: postretro_level_loader::LevelWorld,
        prm_cache_root: PathBuf,
    ) -> Result<(), LevelInstallRejection> {
        // Before parity, navigation, textures, or any other install mutation:
        // release indirect draws rely on this unchanged BVH/index mapping.
        render::validate_level_geometry_ranges(&world.bvh.leaves, world.indices.len())?;
        // The collision trimeshes are built here, also before any mutation, so
        // a static mesh parry rejects fails the load through the same route.
        // Install always follows unload, so what stays untouched is the empty
        // world.
        let collision = crate::level_load::LevelCollision::from_level(&world)?;
        self.level_timings.record("static_collision");
        let mut run = StageRun::on_main_thread(self, world, collision, prm_cache_root);
        run.run_to(self, "set_publish");
        let (world, prm_cache_root) = run.renderer_stage_inputs();
        if self.install_level_renderer_stage(world, prm_cache_root)? {
            run.skip_next();
            run.run_to(self, "model_cache_sweep");
        } else {
            run.stop_short_of_the_world();
            run.run_to(self, "loading_images");
        }
        Ok(())
    }

    /// Environment volumes, per-level view-feel resets and the retained level
    /// tags, then the join seed and level parity a peer is admitted on.
    pub(super) fn install_level_identity(&mut self, world: &postretro_level_loader::LevelWorld) {
        // Before the parity digest is published and before any tick: a peer
        // admitted on this level's digest, and the first tick, resolve against
        // this level's volumes, never an empty or stale set. Assigned whole, so
        // no earlier level's volume survives; an install without a renderer
        // keeps it installed.
        self.install_environment_volumes(world);
        self.view_feel_state = crate::view_feel::ViewFeelState::default();
        self.life_state_eye = Default::default();
        self.view_feel_followed_pawn = None;
        self.view_feel_descriptor = None;
        self.viewmodel_motion = Default::default();
        self.retain_active_level_tags_for_install();
        // The host's level, never a backdrop: every frontend menu layer goes
        // before anything reads the presented pose, so the stand-in the held
        // frames streamed toward is what the commit presents.
        if self.active_level_host_named {
            self.clear_frontend_menu_for_host_level();
        }
        // A backdrop installs under the frontend menu; a level a session plays
        // (`loadLevel`, `restartLevel`, a host-named or launch level) installs
        // with the menu cleared. Counts are written before crossings initialize.
        let session_level = !self.frontend_menu_is_present();
        self.backdrop_installed = !session_level;
        if let Some(session) = self.session.as_mut() {
            let script_ctx = &session.scripting.script_ctx;
            let client = match session.net_endpoint.as_ref() {
                Some(crate::netcode::NetEndpoint::Client { session_status, .. }) => {
                    Some(session_status)
                }
                _ => None,
            };
            session.session_players.begin_level(
                session_level,
                session.seat_table.as_mut(),
                client,
                &script_ctx.registry.borrow(),
                &mut script_ctx.slot_table.borrow_mut(),
            );
        }
        let (join_seed, join_loadout) = {
            let session = self
                .session
                .as_ref()
                .expect("session installed before level install");
            (
                crate::scripting::state_persistence::join_seed_from_persisted_state(
                    session.persisted_state.as_ref(),
                    session.character_claim().0,
                ),
                crate::session::store_saves::join_seed_loadout(session),
            )
        };
        // A host's frontend backdrop names no level to its clients: no parity,
        // no Relevel and so no reveal, and no spawn-pose hint. Joiners wait at
        // their own menu until the host starts a level.
        let host_backdrop = self.frontend_menu_is_present()
            && matches!(
                self.session
                    .as_ref()
                    .and_then(|session| session.net_endpoint.as_ref()),
                Some(crate::netcode::NetEndpoint::Host { .. })
            );
        if let Some(endpoint) = self
            .session
            .as_mut()
            .expect("session installed before level install")
            .net_endpoint
            .as_mut()
        {
            if host_backdrop {
                self.published_level_identity = None;
                endpoint.set_level_parity(None);
                endpoint.set_relevel_catalog_id(None);
                return;
            }
            let level_content_digest =
                crate::runtime_movers::level_content_digest(&world.kinematic_geometry, world);
            let source = self
                .active_level_source
                .as_ref()
                .expect("active level source retained before parity installation");
            endpoint.set_join_seed(join_seed, join_loadout);
            let identity = level_identity(source, &self.content_root);
            self.published_level_identity = Some(identity.clone());
            endpoint.set_level_parity(Some((identity, level_content_digest)));
            endpoint.set_relevel_catalog_id(match source {
                LevelSource::Catalog(id) => Some(id.clone()),
                LevelSource::Path(_) => None,
            });
        }
    }

    /// Presentation descriptors a hot reload deferred to the next model sweep.
    pub(super) fn install_level_deferred_descriptors(&mut self) {
        let scripting = &mut self.level_session_mut().scripting;
        if scripting
            .script_runtime
            .install_deferred_mesh_descriptors(&scripting.script_ctx)
        {
            log::info!(
                "[Scripting] installed deferred presentation descriptors for the next level model sweep"
            );
        }
    }

    /// Segment A of the CPU world install: seed gravity from the level's
    /// authored value (before the data script runs, so a `getGravity()` in
    /// `setupLevel` or a `levelLoad` reaction sees it) and build the runtime
    /// navigation graph. Renderer-free; the nav build reads the un-normalized
    /// navmesh section.
    pub(super) fn install_level_gravity_and_navigation(
        &mut self,
        world: &postretro_level_loader::LevelWorld,
    ) {
        self.nav_graph =
            install_world_gravity_and_nav(world, &self.level_session_mut().scripting.script_ctx);
        self.npc_scheduler = Some(postretro_sim::npc_tiers::NpcScheduler::for_level(world));
    }

    /// The per-level resets of session presentation state: a flash, vignette or
    /// shake decay in flight and a mid-transition input mode never bleed across
    /// a level load.
    pub(super) fn reset_level_presentation(&mut self) {
        let scripting = &mut self.level_session_mut().scripting;
        scripting.flash_decay.reset();
        scripting.vignette_decay.reset();
        scripting.shake_decay.reset();
        scripting.input_mode_tracker.reset();
    }

    /// The session every install stage runs in: installs run only in Loading
    /// and Running, after it exists.
    pub(super) fn level_session_mut(&mut self) -> &mut crate::session::Session {
        self.session
            .as_mut()
            .expect("session installed before level install")
    }

    /// Player render tiers, then textures, UV normalize, geometry and fluid
    /// surfaces. False when no renderer exists, so none of it ran. A renderer
    /// refusal of the level's resources is a rejection.
    // The main-thread oracle's, compiled for tests only: a load's set
    // already holds this work when its bundle commits.
    #[cfg(test)]
    fn install_level_renderer_stage(
        &mut self,
        world: &mut postretro_level_loader::LevelWorld,
        prm_cache_root: &Path,
    ) -> Result<bool, LevelInstallRejection> {
        // Derive material properties from texture names, and take each
        // texture's baked glow strength, so the renderer can populate
        // per-material uniforms without re-parsing. Load prep builds the same
        // table with the same function.
        let texture_materials =
            crate::level_load::level_texture_materials(&world.texture_names, &world.emissive);

        let (shadow_quality, surface_depth_quality, reflection_quality) = {
            let options = &self
                .session
                .as_ref()
                .expect("session installed before level install")
                .player_options;
            (
                options.shadow_quality,
                options.surface_depth_quality,
                options.reflection_quality,
            )
        };
        self.configure_player_shadow_quality(shadow_quality);
        // Before `install_textures`, so every material this level builds is
        // packed at the player's tier rather than built at the default and
        // rewritten.
        self.apply_player_surface_depth_quality(surface_depth_quality);
        // Before the fluid install, which sizes the reflection target from
        // the kept tier. The tier the renderer already holds is a no-op.
        self.apply_player_reflection_quality(reflection_quality);
        let renderer = match self.renderer.as_mut() {
            Some(r) => r,
            None => {
                log::error!("[Engine] install_level_payload called with no renderer");
                return Ok(false);
            }
        };

        // 1. Textures first — uploaded from the .prm sidecars; their slot
        //    dimensions feed the UV normalize pass.
        renderer.install_textures(
            &world.texture_names,
            &world.texture_cache_keys,
            prm_cache_root,
            &texture_materials,
        );
        self.level_timings.record("texture_upload");

        // 2. UV normalize using freshly-uploaded diffuse-texture dimensions.
        //    The parsed level carries texel-space UVs; converted to `[0,1]`
        //    here so install_level_geometry uploads the final values. Staged
        //    loads normalize in prep on the load pool instead.
        renderer.normalize_world_uvs(world);
        self.level_timings.record("uv_normalize");

        // 3. Now geometry: vertex_buffer + index_buffer upload to GPU. The
        //    lightmap and shadowmask payloads move into the upload, which
        //    drops them; the stashed world keeps only their headers.
        let gpu_lighting_payloads = world.take_gpu_lighting_payloads();
        let geometry = render::level_world_to_geometry(world, &texture_materials);
        // Test seam: a refusal no fixture's real data provokes.
        if let Some(error) = super::lifecycle_test_fixtures::take_injected_geometry_install_error()
        {
            return Err(error.into());
        }
        renderer.install_level_geometry(&geometry, gpu_lighting_payloads)?;
        self.level_timings.record("geometry_upload");
        // Fluid surfaces after textures (their UVs normalize by the
        // installed dimensions) and geometry (which drops the last level's).
        renderer.install_fluid_surfaces_in_mode(
            &world.environment_volumes.volumes,
            world.reflection_probes.as_ref(),
            world.reflection_probe_streaming,
        );

        Ok(true)
    }

    /// The level becomes the installed one. After the renderer stage, so every
    /// later read of it sees the normalized vertices.
    pub(super) fn install_level_world(&mut self, world: postretro_level_loader::LevelWorld) {
        self.level_data_row = Some(super::lifecycle_level_data::level_data_row(&world));
        self.level = Some(world);
    }

    /// Static and mover collision, ready before the first game tick and before
    /// the movers spawn into it.
    pub(super) fn install_level_collision(&mut self, collision: crate::level_load::LevelCollision) {
        self.collision_world = collision.static_world;
        self.kinematic_mover_colliders = collision.movers;
    }

    /// One light entity per map-authored light, whose stable `EntityId`s the
    /// bridge's dirty tracker keys off for the level's lifetime. Before the
    /// world stages create the fog entities: both bridges track by id, and
    /// lights take theirs first. The level's set is active by now, and decides
    /// the scripted-sample offset.
    pub(super) fn install_level_light_bridge(&mut self) {
        let (Some(renderer), Some(world), Some(session)) = (
            self.renderer.as_ref(),
            self.level.as_ref(),
            self.session.as_mut(),
        ) else {
            return;
        };
        // Reseed the SH diagnostic per-light visibility bitmap to the installed
        // level's animated-light count; unseeded, the panel re-pulls defaults on
        // the next open.
        #[cfg(feature = "dev-tools")]
        if let Some(debug_ui) = session.debug_ui.as_mut() {
            let diagnostics = &mut debug_ui.sh_diagnostics_state;
            diagnostics.per_light_visible.clear();
            diagnostics
                .per_light_visible
                .resize(renderer.sh_delta_volumes().len(), false);
            diagnostics.seeded = false;
        }
        session.light_bridge.populate_from_level_with_influences(
            &world.lights,
            &world.light_influences,
            world.animation_descriptors(),
            &mut session.scripting.script_ctx.registry.borrow_mut(),
            (renderer.scripted_sample_byte_offset() / 4) as u32,
        );
        session
            .light_bridge
            .set_animated_baked_promotion_roster(world.animated_direct_descriptor_indices());
    }
}
