// The player's Surface Depth range through the real renderer: the fade
// distance each world material's uniform buffer holds on the GPU, across an
// install, a live change, an unload, a full-renderer rebuild and a pending
// texture install. What the range does to the packed bytes is
// `postretro_render_cpu::material_plan`'s; what it draws is
// `see_through_frame_test.rs`'s.
// See: context/lib/resource_management.md §4.6

use postretro_level_format::prm::PrmFormat;
use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
use postretro_render_cpu::surface_depth::{SurfaceDepthQuality, SurfaceDepthTier};
use postretro_render_data::material::{Material, TextureMaterial};

use super::gpu_test_harness::{offscreen_renderer_or_skip, read_uniform_bytes};
use super::renderer_textures::tests::{chain, install_one_triangle, with_one_triangle, write_prm};
use super::specular_style_frame_tests::frame;
use super::{LevelSetId, PreviousLevelSet, Renderer};

const MATERIALS: [TextureMaterial; 1] = [TextureMaterial {
    material: Material::Concrete,
    emissive_strength: 0.0,
    cutout: false,
    translucent: false,
}];

/// A `.prm` whose four-channel surface map carries a real relief band.
struct Relief {
    dir: tempfile::TempDir,
    key: [u8; 32],
}

impl Relief {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a scratch texture cache");
        let key = [0x5Eu8; 32];
        let slots = [
            Some(chain(PrmFormat::Rgba8UnormSrgb, 4, 4, 0x21)),
            Some(chain(PrmFormat::Rgba8Unorm, 4, 4, 0x6C)),
            None,
            None,
        ];
        write_prm(dir.path(), key, slots);
        Self { dir, key }
    }

    fn textures(&self, renderer: &mut Renderer) {
        renderer.install_textures(
            &["concrete_relief".to_owned()],
            &TextureCacheKeysSection {
                keys: vec![self.key],
            },
            self.dir.path(),
            &MATERIALS,
        );
    }

    fn install(&self, renderer: &mut Renderer) {
        self.textures(renderer);
        install_one_triangle(renderer, &MATERIALS);
    }

    /// The same level, resident beside the active one.
    fn build(&self, renderer: &mut Renderer) -> LevelSetId {
        self.textures(renderer);
        with_one_triangle(&MATERIALS, None, None, &[], |geometry| {
            let built = renderer.build_level_set(geometry, Default::default());
            built.expect("level set builds")
        })
    }
}

/// The installed level's one material, as the GPU holds it after a frame.
fn gpu_bytes(renderer: &mut Renderer) -> Vec<u8> {
    frame(renderer);
    let full = renderer.full();
    let level = full.level.as_ref().expect("an installed level");
    assert_eq!(level.gpu_textures.len(), 1);
    read_uniform_bytes(renderer, &level.gpu_textures[0].uniform_buffer, 32)
}

fn at_range(range: f32) -> SurfaceDepthTier {
    SurfaceDepthTier {
        quality: SurfaceDepthQuality::On,
        range,
    }
}

fn fade_distance(bytes: &[u8]) -> f32 {
    f32::from_le_bytes(bytes[20..24].try_into().unwrap())
}

#[test]
fn the_surface_depth_range_reaches_every_install_and_rebuild_and_applies_live() {
    let test = "the_surface_depth_range_reaches_every_install_and_rebuild_and_applies_live";
    let Some(mut renderer) = offscreen_renderer_or_skip(test, 32, 32) else {
        return;
    };
    let relief = Relief::new();
    let authored = Material::Concrete.surface_depth().fade_distance_meters;

    // An offscreen renderer with no scene to say otherwise draws the authored
    // distances.
    assert_eq!(renderer.surface_depth(), SurfaceDepthTier::default());
    relief.install(&mut renderer);
    let at_one = gpu_bytes(&mut renderer);
    assert_eq!(fade_distance(&at_one), authored);

    // Live, on the installed level: the fade distance and nothing else.
    renderer.set_surface_depth(at_range(4.0));
    let live = gpu_bytes(&mut renderer);
    assert_eq!(fade_distance(&live), authored * 4.0);
    assert_eq!(live[..20], at_one[..20]);
    assert_eq!(live[24..], at_one[24..]);

    // Off, then the same range again.
    renderer.set_surface_depth(SurfaceDepthQuality::Off);
    assert!(gpu_bytes(&mut renderer)[8..].iter().all(|&byte| byte == 0));
    renderer.set_surface_depth(at_range(4.0));
    assert_eq!(gpu_bytes(&mut renderer), live);

    // Changed with no level: the next level builds at it.
    renderer.release_level_resources();
    renderer.set_surface_depth(at_range(0.5));
    relief.install(&mut renderer);
    assert_eq!(fade_distance(&gpu_bytes(&mut renderer)), authored * 0.5);

    // Changed between a texture install and its geometry: the staged materials
    // are rewritten too. The flush stands for the frame that follows a change;
    // an install refuses to start on top of pending frame writes.
    renderer.release_level_resources();
    relief.textures(&mut renderer);
    renderer.set_surface_depth(at_range(3.0));
    renderer.queue.flush_skipped_frame();
    install_one_triangle(&mut renderer, &MATERIALS);
    assert_eq!(fade_distance(&gpu_bytes(&mut renderer)), authored * 3.0);

    // Changed with another level resident beside: the active level's materials
    // are rewritten, and the other's as it publishes, once.
    renderer.queue.flush_skipped_frame();
    let first = renderer.active_level_set().expect("an active level");
    let beside = relief.build(&mut renderer);
    renderer.set_surface_depth(at_range(2.0));
    assert_eq!(fade_distance(&gpu_bytes(&mut renderer)), authored * 2.0);
    let publish = |renderer: &mut Renderer, id| {
        let before = renderer.queue.counts().writes;
        renderer.publish_level_set(id, PreviousLevelSet::KeepResident);
        renderer.queue.counts().writes - before
    };
    let rewriting = publish(&mut renderer, beside);
    assert_eq!(fade_distance(&gpu_bytes(&mut renderer)), authored * 2.0);
    let unchanged = publish(&mut renderer, first);
    assert_eq!(fade_distance(&gpu_bytes(&mut renderer)), authored * 2.0);
    assert_eq!(rewriting, unchanged + 1, "its one material, rewritten");
    // The one left resident hears of the next change the same way.
    renderer.set_surface_depth(at_range(3.0));
    renderer.queue.flush_skipped_frame();
    publish(&mut renderer, beside);
    assert_eq!(fade_distance(&gpu_bytes(&mut renderer)), authored * 3.0);
    assert!(renderer.release_level_set(first));

    // A full-renderer rebuild, as after surface recovery.
    renderer.finish_full_init().expect("full init rebuilds");
    relief.install(&mut renderer);
    assert_eq!(fade_distance(&gpu_bytes(&mut renderer)), authored * 3.0);
}
