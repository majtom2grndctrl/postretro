//! Level install's presentation tail: camera pose, fog masks, sprite
//! collections and level sounds.
//! See: context/lib/boot_sequence.md §3

use super::*;

/// Where a level's fog pixel scale and per-cell masks reach the renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LevelFogMasks {
    /// The main-thread install sets them on the active set here.
    Upload,
    /// A load's set was built with both from the same level (its fog target
    /// at the level's pixel scale, its masks, cold fog state), so nothing
    /// reaches the renderer here.
    InSet,
}

/// Where a level's sounds come from.
#[derive(Debug)]
pub(super) enum LevelSounds {
    /// The main-thread oracle decodes the mod's `sounds/` here (test-only).
    #[cfg(test)]
    Load,
    /// A load decoded them on its pool: `None` when its dispatch had no
    /// audio, which decodes none.
    Decoded(Option<postretro_audio::DecodedLevelSounds>),
}

/// The renderer half of the fog bridge: pixel scale and per-cell masks. The
/// fog-volume entities were created with the world.
pub(crate) fn upload_level_fog_masks(
    renderer: &mut render::Renderer,
    world: &postretro_level_loader::LevelWorld,
) {
    renderer.set_fog_pixel_scale(world.fog_pixel_scale);
    renderer.install_fog_cell_masks_for_level(world.fog_cell_masks.clone());
}

/// Hands `register` a sprite collection candidate for every distinct emitter
/// `sprite` in the registry, plus the descriptors' and spawners'. `suppress` is
/// a connected client's: its host-replicated placements never spawned, so their
/// sprites come from the map records.
#[allow(
    clippy::too_many_arguments,
    reason = "one source list, shared by the commit's passes and a capture run"
)]
fn register_level_sprites(
    renderer: &mut render::Renderer,
    particle_render: &mut crate::scripting_systems::particle_render::ParticleRenderCollector,
    world: Option<&postretro_level_loader::LevelWorld>,
    script_ctx: &postretro_entities::ScriptCtx,
    content_root: &Path,
    prm_cache_root: &Path,
    suppress: bool,
    register: impl FnOnce(
        &mut render::Renderer,
        &mut crate::scripting_systems::particle_render::ParticleRenderCollector,
        &lifecycle_sprite_collections::SpriteSources<'_>,
        Vec<lifecycle_sprite_collections::SpriteCollectionCandidate>,
    ),
) {
    let map_entities = world.map_or(&[][..], |world| world.map_entities.as_slice());
    let candidates = {
        let data_registry = script_ctx.data_registry.borrow();
        let projectile_sprites =
            crate::scripting::builtins::data_archetype::projectile_presentation_assets(
                &data_registry.entities,
            )
            .1;
        lifecycle_sprite_collections::discover_sprite_collection_candidates(
            &script_ctx.registry.borrow(),
            projectile_sprites,
            if suppress { map_entities } else { &[] },
            &data_registry.entities,
        )
    };
    register(
        renderer,
        particle_render,
        &lifecycle_sprite_collections::SpriteSources {
            texture_root: &content_root.join("textures"),
            prm_cache_root,
            map_billboard_collections:
                &lifecycle_sprite_collections::map_billboard_sprite_collections(map_entities),
        },
        candidates,
    );
}

/// A capture run's sprite collections, in one pass: it registers after
/// `levelLoad`, so it sees what the commit's two passes see between them.
#[cfg(all(feature = "capture", feature = "observability"))]
pub(crate) fn install_level_sprites(
    renderer: &mut render::Renderer,
    particle_render: &mut crate::scripting_systems::particle_render::ParticleRenderCollector,
    world: &postretro_level_loader::LevelWorld,
    script_ctx: &postretro_entities::ScriptCtx,
    content_root: &Path,
    prm_cache_root: &Path,
) {
    register_level_sprites(
        renderer,
        particle_render,
        Some(world),
        script_ctx,
        content_root,
        prm_cache_root,
        false,
        lifecycle_sprite_collections::install_sprite_collections,
    );
}

impl App {
    /// Place the camera at the pose the installed level's entry resolves to
    /// ([`EntryPose`](crate::startup::entry_pose::EntryPose)), spending the
    /// one-shots it took: a connected client's hint naming this install, and
    /// `--start-pose`, which also moves the local pawn.
    pub(super) fn install_level_camera_pose(&mut self, first_spawn: Option<(Vec3, Vec3)>) {
        let entry = self.installed_entry_pose(first_spawn);
        if entry.hint.is_some() {
            self.spend_install_spawn_pose_hint();
        }
        // Whether the start pose moved the local pawn: what a camera route's
        // record says held it, since a pawnless session places the camera only.
        let start_pose_moved_pawn = if let Some(pose) = entry.start_pose {
            let _ = self.session_boot_config.take_start_pose();
            let moved = self.session.as_ref().is_some_and(|session| {
                crate::startup::start_pose::place_local_pawn(
                    &mut session.scripting.script_ctx.registry.borrow_mut(),
                    pose,
                )
            });
            log::info!(
                "[Startup] start pose {:?} yaw {:.1}° pitch {:.1}° ({})",
                pose.position,
                pose.yaw.to_degrees(),
                pose.pitch.to_degrees(),
                if moved { "local pawn" } else { "camera only" },
            );
            moved
        } else {
            false
        };
        #[cfg(not(feature = "dev-tools"))]
        let _ = start_pose_moved_pawn;
        // Both interpolation endpoints hold the pose too, so a frame before the
        // first tick renders from the pose the settle made resident, and the
        // first tick blends from it rather than from the pawn's origin or the
        // previous level's pose.
        self.hold_camera_at(entry.resolve());
        // A camera route checks its bake against the session's first
        // gameplay level and arms; the pawn and its camera stay as placed.
        #[cfg(feature = "dev-tools")]
        self.playback_level_installed(start_pose_moved_pawn);
    }

    /// The renderer half of the fog bridge: pixel scale and per-cell masks,
    /// unless the level's set was built with them (`LevelFogMasks::InSet`).
    pub(super) fn install_level_fog_masks(&mut self, fog_masks: LevelFogMasks) {
        if fog_masks == LevelFogMasks::Upload
            && let Some(world) = self.level.as_ref()
            && let Some(renderer) = self.renderer.as_mut()
        {
            upload_level_fog_masks(renderer, world);
        }
    }

    /// Sprite collections for every distinct emitter `sprite` in the registry,
    /// map-spawned and descriptor-spawned alike, plus descriptor projectile
    /// bodies and trails, suppressed descriptor emitters, resolved spawner
    /// emitters and the weapon impact collection. Deferred presentation must
    /// have its assets ready before gameplay; uploads stay renderer-owned.
    /// Returns the GPU objects registration created on this thread: a named,
    /// counted exception at a load's commit.
    pub(super) fn install_level_sprite_collections(
        &mut self,
        prm_cache_root: &Path,
        suppress: bool,
    ) -> postretro_renderer::GpuCreationCounts {
        self.register_level_sprites(
            prm_cache_root,
            suppress,
            lifecycle_sprite_collections::install_sprite_collections,
        )
    }

    /// The collections `levelLoad` brought in: those the pass before it had no
    /// candidate for. Also settles the fallback collection over what the level
    /// now holds. Returns what it created, as the first pass does.
    pub(super) fn install_level_load_sprite_collections(
        &mut self,
        prm_cache_root: &Path,
        suppress: bool,
    ) -> postretro_renderer::GpuCreationCounts {
        self.register_level_sprites(
            prm_cache_root,
            suppress,
            lifecycle_sprite_collections::install_new_sprite_collections,
        )
    }

    fn register_level_sprites(
        &mut self,
        prm_cache_root: &Path,
        suppress: bool,
        register: impl FnOnce(
            &mut render::Renderer,
            &mut crate::scripting_systems::particle_render::ParticleRenderCollector,
            &lifecycle_sprite_collections::SpriteSources<'_>,
            Vec<lifecycle_sprite_collections::SpriteCollectionCandidate>,
        ),
    ) -> postretro_renderer::GpuCreationCounts {
        let before = postretro_renderer::gpu_creation_counts();
        let (Some(renderer), Some(session)) = (self.renderer.as_mut(), self.session.as_ref())
        else {
            return Default::default();
        };
        register_level_sprites(
            renderer,
            &mut self.presentation.particle_render,
            self.level.as_ref(),
            &session.scripting.script_ctx,
            &self.content_root,
            prm_cache_root,
            suppress,
            register,
        );
        postretro_renderer::gpu_creation_counts().since(before)
    }

    /// The level's sounds, last in install: decoded here, or registered
    /// from a load's decode.
    pub(super) fn install_level_sounds(&mut self, sounds: LevelSounds) {
        // Sound registry follows level lifetime, parallel to textures: load the
        // level's sounds from `sounds/`, released at unload. Fault-tolerant — a
        // missing directory or undecodable file warns and is skipped; silent if
        // audio init failed (`audio` is `None`). Session-owned; the oracle's
        // decode clones the content root so the `self.session` borrow does not
        // alias the read. Deliberately last in install, after `levelLoad`: safe
        // because `playSound` enqueues an async `SystemReactionCommand` drained
        // a frame later, after install completes, so no reaction observes
        // unloaded sounds.
        #[cfg(test)]
        let content_root = self.content_root.clone();
        if let Some(session) = self.session.as_mut() {
            if let Some(audio) = session.audio.as_mut() {
                match sounds {
                    #[cfg(test)]
                    LevelSounds::Load => audio.load_level_sounds(&content_root),
                    // Registered in sorted path order, whatever order the
                    // pool decoded them in.
                    LevelSounds::Decoded(Some(decoded)) => audio.register_level_sounds(decoded),
                    // A dispatch without audio decoded none, as a level with
                    // no `sounds/` registers none; audio never starts
                    // mid-session, so this replaces the registry with nothing.
                    LevelSounds::Decoded(None) => audio.release_level_sounds(),
                }
            }
            session.refresh_descriptor_sounds();
        }
    }
}
