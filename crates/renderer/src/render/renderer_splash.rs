// Renderer boot-splash API + UI-state methods. The splash half is the small
// app-facing surface over the renderer-owned `BootSplashPass` (install pixels,
// render a black/logo frame, clear). The UI-state methods (snapshot, theme,
// fonts, focus-rect export) back the gameplay/frontend UI and are unrelated to
// the boot splash.
// See: context/lib/boot_sequence.md §1 · context/lib/ui.md

use super::*;

pub use postretro_foundation::PresentationDrawInput;

impl Renderer {
    /// Present an acquired frame handle. Surface ownership stays inside the
    /// renderer; callers only decide whether to present a returned handle.
    pub fn present(&self, handle: PresentHandle) {
        self.queue.assert_empty("present");
        handle.present(self.queue.raw());
    }

    /// Upload the decoded boot-splash logo into the boot splash pass and build
    /// its bind group. The app decodes the PNG on the boot thread and hands the
    /// pixels here — the renderer owns all GPU work. Idempotent: a re-install
    /// (e.g. on resume) swaps the texture. Returns the decoded pixel dimensions
    /// for boot logging.
    pub fn install_splash_pixels(&mut self, loaded: &postretro_ui::UiTexture) -> [u32; 2] {
        self.queue.assert_empty("boot splash install");
        self.boot_splash
            .as_mut()
            .expect("splash pixels require a windowed renderer")
            .install_logo(&self.device, self.queue.raw(), loaded)
    }

    /// Render one boot-splash frame to the swapchain: clear to black, then draw
    /// the logo quad when one is installed. Returns a present handle once a
    /// command buffer is submitted; a transient or recoverable surface failure
    /// returns `Ok(None)` so startup re-requests a redraw WITHOUT advancing its
    /// splash schedule or recording first-frame timings.
    ///
    /// The boot splash writes the swapchain directly — it never touches
    /// `scene_color`, the UI pass, or `UiReadSnapshot` (rendering_pipeline §7.8).
    pub fn render_splash_frame(&mut self) -> Result<Option<PresentHandle>> {
        self.queue.assert_empty("boot splash frame");
        // Splash and loading frames have no camera; commit here so a resize
        // still reconfigures the swapchain once before acquire.
        self.commit_extents();
        let Some(handle) = self.acquire_present_handle("splash frame")? else {
            return Ok(None);
        };

        let view = handle.surface_view();

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Splash Frame Encoder"),
            });

        let viewport = [self.surface_config.width, self.surface_config.height];
        self.boot_splash
            .as_ref()
            .expect("splash rendering requires a windowed renderer")
            .encode(self.queue.raw(), &mut encoder, &view, viewport);

        self.queue
            .submit_unbatched(std::iter::once(encoder.finish()), "boot splash");
        Ok(Some(handle))
    }

    /// Drop the uploaded boot-splash logo so post-handoff frames record nothing.
    /// Called on the boot→content transition and on suspend.
    pub fn clear_splash(&mut self) {
        if let Some(boot_splash) = self.boot_splash.as_mut() {
            boot_splash.clear();
        }
    }

    /// Give an offscreen renderer the boot splash a windowed one has, showing
    /// `loaded`.
    #[cfg(any(test, feature = "test-seams"))]
    pub fn show_splash_for_test(&mut self, loaded: &postretro_ui::UiTexture) {
        self.boot_splash = Some(splash_pass::BootSplashPass::new(
            &self.device,
            self.surface_config.format,
        ));
        self.install_splash_pixels(loaded);
    }

    /// Whether the boot splash still holds its logo.
    #[cfg(any(test, feature = "test-seams"))]
    pub fn holds_splash_logo(&self) -> bool {
        self.boot_splash
            .as_ref()
            .is_some_and(splash_pass::BootSplashPass::holds_logo)
    }

    /// Store the once-per-frame read snapshot. The App calls this just before each
    /// gameplay/frontend render call; the UI pass reads it when it records. Keeps
    /// the render signature stable. The boot splash does NOT use this.
    pub fn set_ui_snapshot(&mut self, snapshot: postretro_ui::UiReadSnapshot) {
        self.full_mut().ui_snapshot = snapshot;
    }

    /// Upload an RGBA8 image (`width * height * 4` bytes) under `key`, so
    /// `image` widgets naming that key draw it. Re-registering a key replaces
    /// it. Engine images, mod `uiImages`, and glyph art all load through here
    /// once the renderer is full-ready.
    ///
    /// Refuses, uploading nothing, an image with a zero axis or one larger
    /// than the device's 2D texture limit: the texture creation would fail
    /// validation, and authored art must never be fatal. The error names the
    /// size so the caller's warning can name the entry.
    pub fn register_ui_image(
        &mut self,
        key: &str,
        rgba: Vec<u8>,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        let max_edge = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > max_edge || height > max_edge {
            return Err(format!(
                "{width}x{height} px is outside the device's 1..={max_edge} px texture size"
            ));
        }
        let image = postretro_ui::UiTexture {
            data: rgba,
            width,
            height,
        };
        let device = &self.device;
        let queue = self.queue.raw();
        let full = self
            .full
            .as_mut()
            .expect("renderer full-init must complete before UI images upload");
        let (texture, bind_group) = full.ui.upload_image(device, queue, &image);
        full.ui_images
            .register_uploaded(key, texture, bind_group, [width, height]);
        Ok(())
    }

    /// Whether `key` is a registered UI image. False before full init.
    pub fn has_ui_image(&self, key: &str) -> bool {
        self.full
            .as_ref()
            .is_some_and(|full| full.ui_images.contains(key))
    }

    /// A decode for `key` is in flight: a widget that draws it before the
    /// upload lands does not warn that the key is unregistered, and a border
    /// draws no missing-texture rim. No-op before full init.
    pub fn expect_ui_image(&self, key: &str) {
        if let Some(full) = self.full.as_ref() {
            full.ui_images.expect(key);
        }
    }

    /// The decode `expect_ui_image` announced for `key` ended, was cancelled,
    /// or was discarded. No-op before full init.
    pub fn stop_expecting_ui_image(&self, key: &str) {
        if let Some(full) = self.full.as_ref() {
            full.ui_images.stop_expecting(key);
        }
    }

    /// The image for `key` did not load and the caller logged why, so a draw
    /// that misses it does not warn again. No-op before full init.
    pub fn ui_image_decode_failed(&self, key: &str) {
        if let Some(full) = self.full.as_ref() {
            full.ui_images.decode_failed(key);
        }
    }

    /// Drop the UI image registered under `key`, releasing its texture. A
    /// retained tree drawing it rebuilds without it. Returns whether the key
    /// was registered; false before full init.
    pub fn unregister_ui_image(&mut self, key: &str) -> bool {
        self.full
            .as_mut()
            .is_some_and(|full| full.ui_images.unregister(key))
    }

    /// Store the elapsed presented-frame time the photosensitivity limiter
    /// ages its window and rate allowance by. The App calls this beside
    /// `set_ui_snapshot`. An input the resolve has not yet consumed (its frame's
    /// acquire failed) is merged, not replaced, so a skipped frame never drops
    /// presented time; the next resolve takes it once.
    pub fn set_limiter_frame(
        &mut self,
        frame: postretro_render_cpu::flash_limiter::LimiterFrameInput,
    ) {
        self.full_mut().limiter_frame.set(frame);
    }

    /// Store the engine-owned fluid view tint (rgb + blend strength) the
    /// resolve packs beside the `screen.*` slots and limits as its own channel.
    /// Held until replaced; `[0.0; 4]` is dry. The App sets it from the camera
    /// eye's fluid presentation, never through a slot.
    pub fn set_fluid_view_tint(&mut self, tint: [f32; 4]) {
        self.full_mut().screen_effects.set_fluid_tint(tint);
    }

    /// Store this frame's app-produced passive presentation instances. The
    /// renderer resolves their template draw data later, where it owns the
    /// `FontSystem`, UI theme, and image registry. They never enter the retained
    /// gameplay-tree or focus/hit-test path.
    pub fn set_presentation_draw_inputs(
        &mut self,
        inputs: Vec<PresentationDrawInput>,
    ) -> Vec<PresentationDrawInput> {
        std::mem::replace(&mut self.full_mut().presentation_inputs, inputs)
    }

    /// Install the committed manifest snapshot used to resolve passive
    /// presentation handles. The renderer owns all widget layout and font work;
    /// this API transfers only VM-free descriptor data.
    pub fn set_presentation_templates(
        &mut self,
        templates: Vec<postretro_scripting_core::data_descriptors::PresentationTemplate>,
    ) {
        self.queue.assert_empty("committed manifest replacement");
        self.full_mut().ui.replace_presentation_templates(templates);
    }

    /// Export the flat hit-test / focus rect list for the TOP gameplay-UI stack
    /// layer against the current surface viewport — the reverse twin of the
    /// app→renderer snapshot. The App reads this after a gameplay render (which
    /// laid out the stack) and feeds it to the focus engine the NEXT frame
    /// (N→N+1 in reverse). Empty when no gameplay layer is active. See: ui.md §4.
    pub fn export_ui_focus_rects(&self) -> postretro_ui::tree::FocusRectList {
        let Self {
            surface_config,
            full,
            ..
        } = self;
        let full = full
            .as_ref()
            .expect("renderer full-init must complete before full-ready paths run");
        let viewport = [surface_config.width, surface_config.height];
        // Resolve each focusable button's `selected`/`checked` predicate
        // against the same frame snapshot the draw build used, so the a11y readback
        // matches the author-wired highlight.
        // The export carries the owner recorded with the retained top layer's
        // layout, not this frame's snapshot: a frame that skipped layout after a
        // stack change still attributes these rects to the tree that made them
        // (`ui.md` §4.1).
        full.ui.export_top_focus_rects(
            viewport,
            &full.ui_snapshot.slot_values,
            &full.ui_snapshot.cell_values,
        )
    }

    /// Install an override UI theme and bump the theme generation. Engine-side
    /// only (no script bridge): a caller hands a fully-merged `UiTheme` (e.g.
    /// `UiTheme::engine_default().with_override(&doc)`), which every subsequent
    /// descriptor build resolves its tokens against. Bumping the generation
    /// invalidates the retained gameplay tree's baked tokens, so the next gameplay
    /// frame rebuilds the tree with the new values even when its descriptor is
    /// unchanged.
    //
    // The production caller is the G1b mod-init drain (`main.rs`): it merges a
    // mod's `theme` tokens over `engine_default` and installs the result here.
    // `Renderer` needs a GPU device, so this seam is exercised by running the
    // engine, not the CPU test suite; the merge it relies on is covered in
    // `theme.rs`.
    pub fn set_ui_theme(&mut self, theme: postretro_ui::theme::UiTheme) {
        let full = self.full_mut();
        full.ui_theme = theme;
        full.ui_theme_generation = full.ui_theme_generation.wrapping_add(1);
    }
}
