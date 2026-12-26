// The UI's font system: the engine's embedded typefaces, the families mods
// register, the shaping layout and drawing share, and text measuring.
// See: context/lib/ui.md §1, §5

mod faces;
mod family_files;
mod run_cache;

use std::path::Path;
use std::sync::Arc;

use cosmic_text::{Attrs, Buffer as TextBuffer, Family, Hinting, Metrics, Shaping, fontdb};
use postretro_scripting_core::data_descriptors::FontFamilyFiles;
use postretro_scripting_core::ui::descriptor::{FontStyle, FontWeight};

use faces::{FaceTable, FamilyFaces, FontSource};

// Both default faces are embedded, so the OFL text they require cannot ride
// along in a content tree the way it did when these files lived under
// `content/base/fonts/`. It lives in `core/licenses/`, which every payload
// copies whether or not the game that payload ships supplies fonts of its own.

/// Engine default UI typeface: Inter, every weight (SIL Open Font License 1.1).
const UI_FONT_TTF: &[u8] = include_bytes!("../assets/fonts/InterVariable.ttf");

/// Family name the engine registers `UI_FONT_TTF` under.
pub const UI_FONT_FAMILY: &str = "Inter";

/// Engine default UI monospace typeface: JetBrains Mono, every weight (SIL Open
/// Font License 1.1).
const UI_MONO_FONT_TTF: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Variable.ttf");

/// Family name the engine registers `UI_MONO_FONT_TTF` under.
pub const UI_MONO_FONT_FAMILY: &str = "JetBrains Mono";

/// cosmic-text shapes against a `Metrics { font_size, line_height }`.
const LINE_HEIGHT_FACTOR: f32 = 1.25;

/// Device-pixel font size from which text is snapped: its letters sit whole
/// pixels apart. The letter atlas then stores each of them once instead of once
/// per quarter pixel it lands on. Large letters cost the most to store and show
/// uneven spacing the least.
const SNAPPED_TEXT_MIN_SIZE: f32 = 32.0;

/// Whether text `device_font_size` device pixels high is snapped. The only
/// place that decides it.
fn text_is_snapped(device_font_size: f32) -> bool {
    device_font_size >= SNAPPED_TEXT_MIN_SIZE
}

/// What a run of text asks to be drawn in: a theme-resolved family, weight and
/// style. Layout and drawing hand the same request to [`FontSystem::attrs`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FaceRequest<'a> {
    pub family: &'a str,
    pub weight: FontWeight,
    pub style: FontStyle,
}

impl<'a> FaceRequest<'a> {
    /// `family` upright at the engine's regular weight.
    pub fn regular(family: &'a str) -> Self {
        Self {
            family,
            weight: FontWeight::REGULAR,
            style: FontStyle::Normal,
        }
    }
}

/// cosmic-text's font system beside the table of registered families. Layout
/// and drawing share one per session, so both draw a request from the same file.
pub struct FontSystem {
    cosmic: cosmic_text::FontSystem,
    faces: FaceTable,
    /// Counts registrations. A new family can change how any text shapes.
    generation: u64,
    /// Names the next face's database alias. Never reused, so nothing cached
    /// under a replaced face can answer for its successor.
    next_alias: u64,
    ui_frames_since_cleanup: u32,
}

/// Build a `FontSystem` over the host's fonts with the embedded Inter (body)
/// and JetBrains Mono (mono) families registered.
pub fn build_font_system() -> FontSystem {
    FontSystem::with_engine_families(cosmic_text::FontSystem::new())
}

/// `build_font_system` without reading the host: no system font scan, and an
/// `en-US` locale instead of the host's. Test fixtures use it so a machine's
/// installed fonts or missing locale (cosmic-text warns when `LANG` is unset)
/// cannot change what they shape or log.
pub fn build_embedded_font_system() -> FontSystem {
    FontSystem::with_engine_families(cosmic_text::FontSystem::new_with_locale_and_db(
        "en-US".to_owned(),
        fontdb::Database::new(),
    ))
}

impl FontSystem {
    fn with_engine_families(cosmic: cosmic_text::FontSystem) -> Self {
        let mut fonts = Self {
            cosmic,
            faces: FaceTable::default(),
            generation: 0,
            next_alias: 0,
            ui_frames_since_cleanup: 0,
        };
        for (family, bytes) in [
            (UI_FONT_FAMILY, UI_FONT_TTF),
            (UI_MONO_FONT_FAMILY, UI_MONO_FONT_TTF),
        ] {
            let face = fonts
                .load_whole_file(Arc::new(bytes), FontStyle::Normal)
                .expect("the embedded font is a valid typeface");
            let faces = FamilyFaces {
                normal: vec![face],
                italic: Vec::new(),
            };
            fonts.install_family(family, FontSource::Engine, faces);
        }
        fonts
    }

    /// The cosmic-text system, for shaping and rasterizing. Ask it for text
    /// through [`Self::attrs`], never by family name: a registered family is
    /// not in its database under that name.
    pub fn cosmic_mut(&mut self) -> &mut cosmic_text::FontSystem {
        &mut self.cosmic
    }

    /// Moves whenever a family registers.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the engine or a mod registered `family`. A host font never counts.
    pub fn family_is_registered(&self, family: &str) -> bool {
        self.faces.contains(family)
    }

    /// Load and register one `ModManifest.fonts` family, its paths relative to
    /// `mod_root`. A file that cannot be used is warned about and skipped.
    /// Returns `false`, leaving any earlier registration in place, when no
    /// upright file loads.
    pub fn register_mod_family(
        &mut self,
        mod_root: &Path,
        family: &str,
        files: &FontFamilyFiles,
    ) -> bool {
        let Some(faces) = self.load_family_files(mod_root, family, files) else {
            return false;
        };
        self.install_family(family, FontSource::Mod, faces);
        true
    }

    fn install_family(&mut self, family: &str, source: FontSource, faces: FamilyFaces) {
        for unused in self.faces.insert(family, source, faces) {
            self.cosmic.db_mut().remove_face(unused);
        }
        self.generation += 1;
        self.forget_shaped_runs();
    }

    /// Let every substitution warn again. Called with each theme install, since
    /// a theme can ask its families for new weights.
    pub fn rearm_substitution_warnings(&mut self) {
        self.faces.rearm_warnings();
    }

    /// The attributes that shape and draw `content` as `request` asks. This is
    /// the one place that picks a file for a weight and style; a request with no
    /// exact match draws its nearest and warns. A family nobody registered
    /// passes through to the host's fonts.
    ///
    /// They are also the shaped-run cache's key, so layout and drawing reuse
    /// each other's words only while both shape with exactly these.
    pub fn attrs<'a>(&'a mut self, request: FaceRequest<'a>, content: &str) -> Attrs<'a> {
        let (name, weight) = self
            .faces
            .pick(request.family, request.weight, request.style)
            .unwrap_or((request.family, request.weight));
        // The requested style, not the picked file's: cosmic-text slants an
        // upright face only when it is asked for italic.
        let style = match request.style {
            FontStyle::Normal => fontdb::Style::Normal,
            FontStyle::Italic => fontdb::Style::Italic,
        };
        Attrs::new()
            .family(Family::Name(name))
            .weight(fontdb::Weight(weight.get()))
            .style(style)
            .metadata(run_cache::sharing_group(content))
    }
}

/// Shape `content` at its size in device pixels. Layout measures what this
/// returns and the renderer draws it, so a box fits its letters. A line wraps
/// where its unrounded advances outgrow the width in `bounds`; layout passes
/// none and never wraps.
///
/// A word shaped before, at any size, comes from the run cache. Add nothing to
/// the attributes that tells one text from another: they are part of its key.
pub fn shape_text(
    font_system: &mut FontSystem,
    content: &str,
    device_font_size: f32,
    face: FaceRequest<'_>,
    bounds: Option<[f32; 2]>,
) -> TextBuffer {
    let metrics = Metrics::new(device_font_size, device_font_size * LINE_HEIGHT_FACTOR);
    let mut buffer = TextBuffer::new(font_system.cosmic_mut(), metrics);
    if text_is_snapped(device_font_size) {
        // Rounds each letter's advance to a whole pixel.
        buffer.set_hinting(Hinting::Enabled);
    }
    buffer.set_size(
        bounds.map(|[width, _]| width),
        bounds.map(|[_, height]| height),
    );
    buffer.set_text(
        content,
        &font_system.attrs(face, content),
        Shaping::Advanced,
        None,
    );
    buffer.shape_until_scroll(font_system.cosmic_mut(), false);
    buffer
}

/// The size of one text in logical pixels, measured as it will draw: `font_size`
/// is logical, and `scale` is the device pixels per logical pixel. A snapped
/// text's logical width therefore depends on the scale.
pub fn measure_run(
    font_system: &mut FontSystem,
    content: &str,
    font_size: f32,
    face: FaceRequest<'_>,
    scale: f32,
) -> (f32, f32) {
    // A window with no area has no scale to draw at.
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let buffer = shape_text(font_system, content, font_size * scale, face, None);

    let mut width = 0.0_f32;
    let mut lines = 0;
    for run in buffer.layout_runs() {
        // Not `line_w`: cosmic-text adds that up before it rounds the advances.
        width = width.max(run.glyphs.iter().map(|glyph| glyph.w).sum());
        lines += 1;
    }
    let line_height = font_size * LINE_HEIGHT_FACTOR;
    (width / scale, lines.max(1) as f32 * line_height)
}

#[cfg(test)]
mod tests;
