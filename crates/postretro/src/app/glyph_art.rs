// Glyphs: the mod's art loads into the UI image registry, and each frame's
// snapshot resolves every `glyph` widget into the image or text it draws.
// Presentation templates' glyphs are resolved by `template_glyphs` on change.
// See: context/lib/ui.md §4 · context/lib/input.md §2, §6

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Component, Path};

use postretro_ui::descriptor::{ColorValue, ImageWidget, SpacerWidget, TextWidget, Widget};

use crate::input::{
    Command, DeviceFamily, EffectiveTable, GlyphDirs, GlyphView, glyph_key, resolve_glyph,
};
use crate::*;

#[path = "template_glyphs.rs"]
mod template_glyphs;

/// The glyph art the renderer holds: what it was loaded for, and the image
/// keys it produced.
#[derive(Debug, Default)]
pub(crate) struct GlyphArtState {
    /// The author's glyph directories and the committed staged-reload generation
    /// the art was read at. `None` until the first load.
    loaded: Option<(GlyphDirs, Option<u64>)>,
    keys: HashSet<String>,
    /// Glyph `command` ids already reported as unknown, so a bad id warns once
    /// rather than every frame. Interior: the per-frame resolve reads the
    /// session shared.
    warned_unknown_commands: RefCell<HashSet<String>>,
    /// Counts completed art loads, so glyphs resolved before the art arrived
    /// resolve again once it has.
    art_generation: u64,
    /// The presentation templates whose glyphs resolve against this art.
    templates: template_glyphs::TemplateGlyphs,
}

impl GlyphArtState {
    /// Whether the loaded art still matches the author's directories and the
    /// latest committed staged reload. A settled frame only compares; nothing allocates.
    fn is_current(&self, glyphs: &GlyphDirs, reload_generation: Option<u64>) -> bool {
        self.loaded
            .as_ref()
            .is_some_and(|(dirs, generation)| dirs == glyphs && *generation == reload_generation)
    }

    /// Forget the uploaded art so the next sync registers it again: other
    /// images just took its keys. The reload bumps the art generation, so only
    /// template sets holding a glyph re-send.
    pub(crate) fn invalidate(&mut self) {
        self.loaded = None;
    }

    /// The renderer holding the art and the presentation templates is gone:
    /// upload the art again and re-send every installed template set, glyph
    /// or not, to the next one.
    pub(crate) fn forget_renderer(&mut self) {
        self.invalidate();
        self.templates.resend();
    }

    /// The keys the art registered, once it is loaded for the current
    /// directories; `None` before the first load.
    fn loaded_keys(&self) -> Option<&HashSet<String>> {
        self.loaded.as_ref().map(|_| &self.keys)
    }

    /// Warn once per unknown glyph `command` id.
    fn warn_unknown_command(&self, command: &str) {
        let mut warned = self.warned_unknown_commands.borrow_mut();
        if !warned.contains(command) {
            log::warn!("[UI] glyph widget names unknown command `{command}`; it draws nothing");
            warned.insert(command.to_string());
        }
    }
}

/// The directories the author's `input.glyphs` names, in family order.
fn declared_dirs(glyphs: &GlyphDirs) -> Vec<String> {
    [
        &glyphs.keyboard_mouse,
        &glyphs.xbox,
        &glyphs.playstation,
        &glyphs.nintendo,
    ]
    .into_iter()
    .flatten()
    .cloned()
    .collect()
}

/// A directory inside the mod root: relative, with no `..`.
fn is_mod_relative(dir: &str) -> bool {
    Path::new(dir)
        .components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

/// Decode every PNG in `<mod_root>/<dir>`, as `(key, rgba, width, height)`.
fn read_glyph_dir(mod_root: &Path, dir: &str) -> Vec<(String, Vec<u8>, u32, u32)> {
    if !is_mod_relative(dir) {
        log::warn!("[UI] input.glyphs directory `{dir}` must stay inside the mod; skipping it");
        return Vec::new();
    }
    let path = mod_root.join(dir);
    let Ok(entries) = std::fs::read_dir(&path) else {
        log::warn!(
            "[UI] input.glyphs directory `{dir}` is not readable at {}; glyphs draw input names",
            path.display()
        );
        return Vec::new();
    };
    let mut images = Vec::new();
    for entry in entries.flatten() {
        let file = entry.path();
        if file.extension().and_then(|ext| ext.to_str()) != Some("png") {
            continue;
        }
        let Some(stem) = file.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        match image::open(&file) {
            Ok(decoded) => {
                let rgba = decoded.to_rgba8();
                let (width, height) = rgba.dimensions();
                images.push((glyph_key(dir, stem), rgba.into_raw(), width, height));
            }
            Err(err) => log::warn!("[UI] glyph art {} did not decode: {err}", file.display()),
        }
    }
    images
}

impl App {
    /// Load the mod's glyph art once the renderer can take it, and again when
    /// the declared directories change or a staged reload commits (its art may
    /// have changed in the same directories). A failed, stale, or rejected
    /// staged build leaves the art alone. Cheap otherwise.
    ///
    /// The mod's `uiImages` and the engine's images sync first; when they
    /// re-register, the glyph art follows so a glyph keeps any key both claim.
    /// Once every image source is known, a committed manifest's tree
    /// backgrounds are checked for keys none of them registers.
    pub(crate) fn sync_glyph_art(&mut self) {
        if self.sync_ui_images()
            && let Some(session) = self.session.as_mut()
        {
            session.glyph_art.invalidate();
        }
        self.reload_glyph_art_if_stale();
        if let Some(session) = self.session.as_mut()
            && let Some(glyph_keys) = session.glyph_art.loaded_keys()
        {
            session.mod_ui_images.warn_unknown_backgrounds(glyph_keys);
        }
        self.refresh_template_glyphs();
    }

    fn reload_glyph_art_if_stale(&mut self) {
        let (Some(session), Some(renderer)) = (self.session.as_mut(), self.renderer.as_mut())
        else {
            return;
        };
        if !renderer.is_full_ready() {
            return;
        }
        let reload_generation = session
            .scripting
            .script_runtime
            .committed_staged_manifest_generation();
        let glyphs = &session.bindings.author().glyphs;
        if session.glyph_art.is_current(glyphs, reload_generation) {
            return;
        }
        let glyphs = glyphs.clone();
        let dirs = declared_dirs(&glyphs);
        let mut keys = HashSet::new();
        for dir in &dirs {
            for (key, rgba, width, height) in read_glyph_dir(&self.content_root, dir) {
                match renderer.register_ui_image(&key, rgba, width, height) {
                    Ok(()) => {
                        keys.insert(key);
                    }
                    Err(err) => log::warn!("[UI] glyph art `{key}` did not load ({err})"),
                }
            }
        }
        if !dirs.is_empty() {
            log::info!(
                "[UI] loaded {} glyph image(s) from {} directories",
                keys.len(),
                dirs.len()
            );
        }
        // Glyph art wins a key a loading screen uploaded; that load must not
        // release it.
        session.loading_screen.disown_images(&keys);
        session.glyph_art.loaded = Some((glyphs, reload_generation));
        session.glyph_art.keys = keys;
        session.glyph_art.art_generation += 1;
        session
            .mod_ui_images
            .warn_glyph_collisions(&session.glyph_art.keys);
    }
}

/// What one glyph widget draws this frame. An unknown command ID draws
/// nothing and warns once; an irrelevant command draws nothing silently.
fn resolved_widget(
    glyph: &postretro_ui::descriptor::GlyphWidget,
    table: &EffectiveTable,
    glyphs: &GlyphDirs,
    family: DeviceFamily,
    art: &GlyphArtState,
) -> Widget {
    let view = match Command::from_id(&glyph.command) {
        Some(command) => {
            resolve_glyph(table, glyphs, family, command, |key| art.keys.contains(key))
        }
        None => {
            art.warn_unknown_command(&glyph.command);
            None
        }
    };
    match view {
        Some(GlyphView::Art(asset)) => Widget::Image(ImageWidget {
            asset,
            width: None,
            height: None,
            id: glyph.id.clone(),
            focus_neighbors: Default::default(),
            label: None,
            decorative: true,
            visible_when: glyph.visible_when.clone(),
            role: None,
        }),
        Some(GlyphView::Label(content)) => Widget::Text(TextWidget {
            content,
            font_size: 16.0,
            color: ColorValue::Token("ok".to_string()),
            id: glyph.id.clone(),
            focus_neighbors: Default::default(),
            font: Some("mono".to_string()),
            font_weight: None,
            font_style: None,
            bind: None,
            style_ranges: None,
            visible_when: glyph.visible_when.clone(),
            role: None,
            mask: false,
            text_shadow: glyph.text_shadow.clone(),
        }),
        None => Widget::Spacer(SpacerWidget {
            flex_grow: 0.0,
            id: glyph.id.clone(),
            visible_when: glyph.visible_when.clone(),
            role: None,
        }),
    }
}

fn resolve_in(
    widget: &mut Widget,
    table: &EffectiveTable,
    glyphs: &GlyphDirs,
    family: DeviceFamily,
    art: &GlyphArtState,
) {
    match widget {
        Widget::Glyph(glyph) => *widget = resolved_widget(glyph, table, glyphs, family, art),
        Widget::VStack(container) | Widget::HStack(container) => {
            for child in &mut container.children {
                resolve_in(child, table, glyphs, family, art);
            }
        }
        Widget::Grid(grid) => {
            for child in &mut grid.children {
                resolve_in(child, table, glyphs, family, art);
            }
        }
        _ => {}
    }
}

/// Replace every `glyph` widget in the snapshot's trees with what it draws on
/// the current family. A changed glyph changes the descriptor, so the retained
/// layer rebuilds on the frame after a rebinding or a family switch.
pub(crate) fn resolve_snapshot_glyphs(
    snapshot: &mut postretro_ui::UiReadSnapshot,
    session: &crate::session::Session,
) {
    let table = session.bindings.table();
    let glyphs = &session.bindings.author().glyphs;
    let family = session.device_family.current();
    for entry in &mut snapshot.trees {
        resolve_in(
            &mut entry.descriptor.root,
            table,
            glyphs,
            family,
            &session.glyph_art,
        );
    }
}

#[cfg(test)]
#[path = "glyph_art_tests.rs"]
mod tests;
