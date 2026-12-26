// Live preview's swap of the installed level's skies for freshly assembled ones.
// See: context/plans/in-progress/living-sky/index.md (Decisions, Authoring)

use postretro_level_format::sky::SkySection;

use super::*;

impl Renderer {
    /// Replaces the installed level's skies with `section`, whose textures name
    /// the level's own. The old images are let go before the new ones are made,
    /// so one sky's images are held. Controls past the ones drawn so far stand
    /// at their starts. Call between frames. False in a level with no sky.
    pub fn replace_level_sky(&mut self, section: &SkySection) -> bool {
        let Self {
            device,
            queue,
            full,
            ..
        } = self;
        let Some(full) = full.as_deref_mut() else {
            return false;
        };
        let Some(level) = full.level.as_mut() else {
            return false;
        };
        let Some(old) = level.sky.take() else {
            return false;
        };
        let carried = old.carried_motion();
        drop(old);
        let _installation = queue.installation();
        let _claim = postretro_memory::scope(
            postretro_memory::Family::Materials,
            level.id.lifetime(),
        );
        let mut sky = full
            .sky
            .build(device, queue.raw(), section, level.glossy.is_some());
        sky.carry_motion(carried);
        level.sky = Some(sky);
        true
    }
}
