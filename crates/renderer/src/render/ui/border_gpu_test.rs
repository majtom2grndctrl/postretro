// Headless GPU proof for the 9-slice `border`: fixed corners, stretched edges
// and centre, tint, scale, `drawCenter`, and the missing-texture rim, through
// the real retained tree path. Self-skips when no GPU adapter is present.
// See: context/lib/ui.md §1, context/lib/testing_guide.md §3

use super::descriptor::{
    Align, AnchoredTree, Border, ColorValue, ContainerWidget, SpacingValue, Widget,
};
use super::layout::Anchor;
use super::theme::UiTheme;
use super::{UiComposition, UiImageRegistry, UiPass};
use crate::render::gpu_test_harness::{GpuCtx, Readback, read_texture_rgba8_staged, try_init_gpu};
use crate::render::uploads::UploadQueue;

/// The reference canvas, so one logical px is one device px.
const TARGET: [u32; 2] = [1280, 720];
const KEY: &str = "test/frame";

/// 4-texel corners around a middle one texel wide: any filtering across a cut
/// would tint a whole stretched edge.
const CORNER: u32 = 4;
const SIDE: u32 = 2 * CORNER + 1;

/// The panel's top-left corner.
const ORIGIN: u32 = 16;

const FILL: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const FILL_RGBA: [u8; 4] = [0, 0, 0, 255];
const EDGE_RGBA: [u8; 4] = [0, 255, 0, 255];
const CENTER_RGBA: [u8; 4] = [0, 0, 255, 255];
const MAGENTA_RGBA: [u8; 4] = [255, 0, 255, 255];
const CLEAR_RGBA: [u8; 4] = [255, 255, 255, 255];

/// Green edges, a blue centre, and a different red-led color in every corner
/// texel.
fn source_texel(x: u32, y: u32) -> [u8; 4] {
    match (x == CORNER, y == CORNER) {
        (true, true) => CENTER_RGBA,
        (true, false) | (false, true) => EDGE_RGBA,
        (false, false) => [255, (x * 28) as u8, (y * 28) as u8, 255],
    }
}

fn frame_texture() -> postretro_ui::UiTexture {
    postretro_ui::UiTexture {
        data: (0..SIDE * SIDE)
            .flat_map(|at| source_texel(at % SIDE, at / SIDE))
            .collect(),
        width: SIDE,
        height: SIDE,
    }
}

fn border() -> Border {
    Border {
        texture: KEY.into(),
        slice: [CORNER as f32; 4],
        tint: ColorValue::Literal([1.0; 4]),
        scale: None,
        draw_center: true,
    }
}

/// A filled, bordered stack `size` logical px large at `ORIGIN`.
fn panel(size: [u32; 2], border: Border) -> postretro_ui::UiTreeEntry {
    let root = Widget::VStack(ContainerWidget {
        gap: SpacingValue::Literal(0.0),
        padding: SpacingValue::Literal(size[1] as f32 / 2.0),
        align: Align::Start,
        width: Some(size[0] as f32),
        scroll: None,
        fill: Some(ColorValue::Literal(FILL)),
        border: Some(border),
        id: None,
        focus_neighbors: Default::default(),
        focus: None,
        local_state: None,
        visible_when: None,
        role: None,
        children: Vec::new(),
    });
    let tree = AnchoredTree::passthrough(Anchor::TopLeft, [ORIGIN as f32; 2], root);
    postretro_ui::UiTreeEntry {
        name: "panel".into(),
        tier: postretro_ui::modal_stack::ScopeTier::Engine,
        capture_mode: tree.capture_mode,
        descriptor: tree,
        on_commit: None,
    }
}

struct Fixture {
    ctx: GpuCtx,
    pass: UiPass,
    registry: UiImageRegistry,
}

impl Fixture {
    /// `None` without a GPU adapter. No texture is registered yet.
    fn new() -> Option<Self> {
        let Some(ctx) = try_init_gpu() else {
            eprintln!("[border_gpu_test] skipping: no GPU adapter available");
            return None;
        };
        let pass = UiPass::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8UnormSrgb);
        Some(Self {
            ctx,
            pass,
            registry: UiImageRegistry::default(),
        })
    }

    fn with_texture() -> Option<Self> {
        let mut fixture = Self::new()?;
        fixture.register();
        Some(fixture)
    }

    fn register(&mut self) {
        let (texture, bind_group) =
            self.pass
                .upload_image(&self.ctx.device, &self.ctx.queue, &frame_texture());
        self.registry
            .register_uploaded(KEY, texture, bind_group, [SIDE, SIDE]);
    }

    /// Draw one frame of `entry` over a white clear.
    fn render(&mut self, entry: &postretro_ui::UiTreeEntry) -> Readback {
        let Self {
            ctx,
            pass,
            registry,
        } = self;
        let mut fonts = postretro_ui::text::build_font_system();
        let layers = [pass.layout_gameplay_tree(
            &mut fonts,
            0,
            entry,
            TARGET,
            registry.image_sizes(),
            registry.image_sizes_generation(),
            &std::collections::HashMap::new(),
            &super::tree::CellValues::new(),
            &UiTheme::engine_default(),
            0,
            postretro_ui::tree::TweenClock::easing(0.0),
            postretro_ui::tree::ScrollInput::default(),
        )];
        let white = pass.white_bind_group().clone();
        let composition = UiComposition::from_layer_draws(&layers, &white, registry);

        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("border offscreen target"),
            size: wgpu::Extent3d {
                width: TARGET[0],
                height: TARGET[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("border encoder"),
            });
        let uploads = UploadQueue::new(&ctx.device, ctx.queue.clone(), true);
        pass.encode(
            &mut fonts,
            &ctx.device,
            &uploads,
            &mut encoder,
            &view,
            TARGET,
            wgpu::LoadOp::Clear(wgpu::Color::WHITE),
            &composition,
            Default::default(),
        );
        let frame =
            read_texture_rgba8_staged(ctx, &uploads, &target, TARGET[0], TARGET[1], encoder);
        pass.mark_submitted();
        frame
    }
}

/// A pixel `(x, y)` from the panel's top-left.
fn at(frame: &Readback, x: u32, y: u32) -> [u8; 4] {
    frame.at(ORIGIN + x, ORIGIN + y)
}

fn assert_near(got: [u8; 4], want: [u8; 4], what: &str) {
    assert!(
        got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 2),
        "{what}: got {got:?}, want {want:?}",
    );
}

/// `rgba` as sRGB bytes multiplied by the linear `tint`.
fn tinted(rgba: [u8; 4], tint: [f32; 4]) -> [u8; 4] {
    let decode = |byte: u8| {
        let c = f32::from(byte) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let encode = |c: f32| {
        let srgb = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0).round() as u8
    };
    [
        encode(decode(rgba[0]) * tint[0]),
        encode(decode(rgba[1]) * tint[1]),
        encode(decode(rgba[2]) * tint[2]),
        255,
    ]
}

/// The texel a panel pixel at `at` along an axis `extent` long samples when a
/// corner texel covers one pixel.
fn texel(at: u32, extent: u32) -> u32 {
    if at < CORNER {
        at
    } else if at >= extent - CORNER {
        SIDE - (extent - at)
    } else {
        CORNER
    }
}

#[test]
fn border_corners_stay_fixed_and_edges_stretch_at_two_sizes_under_the_tint() {
    let Some(mut fixture) = Fixture::with_texture() else {
        return;
    };
    for tint in [[1.0; 4], [0.5, 0.25, 0.75, 1.0]] {
        for size in [[24, 20], [300, 120]] {
            let border = Border {
                tint: ColorValue::Literal(tint),
                ..border()
            };
            let frame = fixture.render(&panel(size, border));
            // Every pixel: corner texels map one to one, and each stretched
            // region is its own flat color right up to the cuts.
            for y in 0..size[1] {
                for x in 0..size[0] {
                    let source = source_texel(texel(x, size[0]), texel(y, size[1]));
                    assert_near(
                        at(&frame, x, y),
                        tinted(source, tint),
                        &format!("{size:?} panel, tint {tint:?}, pixel ({x}, {y})"),
                    );
                }
            }
            for (x, y) in [(size[0], 0), (0, size[1])] {
                assert_eq!(at(&frame, x, y), CLEAR_RGBA, "outside a {size:?} panel");
            }
        }
    }
}

#[test]
fn border_without_its_center_shows_the_fill_inside_the_same_frame() {
    let Some(mut fixture) = Fixture::with_texture() else {
        return;
    };
    let frame = fixture.render(&panel(
        [100, 60],
        Border {
            draw_center: false,
            ..border()
        },
    ));
    for (x, y) in [(CORNER, CORNER), (50, 30), (99 - CORNER, 59 - CORNER)] {
        assert_eq!(at(&frame, x, y), FILL_RGBA, "centre pixel ({x}, {y})");
    }
    assert_near(at(&frame, 50, CORNER - 1), EDGE_RGBA, "top edge");
    assert_near(at(&frame, 0, 0), source_texel(0, 0), "corner");
}

#[test]
fn border_scale_sets_the_drawn_corner_size_without_moving_the_cut() {
    let Some(mut fixture) = Fixture::with_texture() else {
        return;
    };
    let frame = fixture.render(&panel(
        [100, 60],
        Border {
            scale: Some(2.0),
            ..border()
        },
    ));
    let corner = 2 * CORNER;
    // Red leads in the corner, up to its last pixel; the edge starts pure.
    assert!(at(&frame, corner - 1, 0)[0] > 250);
    assert_near(at(&frame, corner, 0), EDGE_RGBA, "first top-edge pixel");
    assert_near(
        at(&frame, corner, corner),
        CENTER_RGBA,
        "first centre pixel",
    );
    assert_near(
        at(&frame, 0, corner - 1),
        source_texel(0, CORNER - 1),
        "corner's last row",
    );
}

#[test]
fn border_with_a_missing_texture_draws_a_magenta_rim_and_warns_once() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let entry = panel([100, 60], border());
    let capture = postretro_test_log_capture::LogCapture::start();
    fixture.render(&entry);
    let frame = fixture.render(&entry);
    capture.assert_logged_once(log::Level::Warn, "'test/frame' is not registered");
    assert_eq!(at(&frame, 0, 0), MAGENTA_RGBA);
    assert_eq!(at(&frame, 50, CORNER - 1), MAGENTA_RGBA);
    assert_eq!(at(&frame, 50, CORNER), FILL_RGBA, "content stays readable");

    fixture.register();
    let frame = fixture.render(&entry);
    assert_near(at(&frame, 0, 0), source_texel(0, 0), "a late upload");
}

#[test]
fn border_whose_texture_is_decoding_waits_and_a_failed_decode_draws_the_rim() {
    let Some(mut fixture) = Fixture::new() else {
        return;
    };
    let entry = panel([100, 60], border());
    let capture = postretro_test_log_capture::LogCapture::start();
    fixture.registry.expect(KEY);
    let frame = fixture.render(&entry);
    assert_eq!(at(&frame, 0, 0), FILL_RGBA, "no rim while decoding");
    fixture.registry.decode_failed(KEY);
    let frame = fixture.render(&entry);
    assert_eq!(at(&frame, 0, 0), MAGENTA_RGBA);
    capture.assert_not_logged(log::Level::Warn, KEY);
}
