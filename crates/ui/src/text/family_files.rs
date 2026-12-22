// Font files into database faces: reading a mod family's files, and declaring
// each face by its manifest keys rather than by what the file says of itself.
// See: context/lib/ui.md §5

use std::path::Path;
use std::sync::Arc;

use cosmic_text::fontdb;
use cosmic_text::skrifa::{FontRef, MetadataProvider, Tag};
use postretro_scripting_core::data_descriptors::{FontFamilyFiles, FontFiles};
use postretro_scripting_core::ui::descriptor::{FontStyle, FontWeight};

use super::FontSystem;
use super::faces::{Face, FamilyFaces};

type FontBytes = Arc<dyn AsRef<[u8]> + Send + Sync>;

/// What a font file says about its own weight.
struct DeclaredWeights {
    /// The weight range of a variable file, cut to whole authored weights.
    variable: Option<(FontWeight, FontWeight)>,
    single: FontWeight,
}

impl FontSystem {
    /// Load every file of a family. `None` when no upright file loads; an
    /// italic file alone does not make a family.
    pub(super) fn load_family_files(
        &mut self,
        mod_root: &Path,
        family: &str,
        files: &FontFamilyFiles,
    ) -> Option<FamilyFaces> {
        let normal = self.load_side(mod_root, family, &files.normal, FontStyle::Normal);
        if normal.is_empty() {
            log::warn!("[UI] mod font '{family}' has no usable upright file; not registering it");
            return None;
        }
        let italic = files.italic.as_ref().map_or_else(Vec::new, |files| {
            self.load_side(mod_root, family, files, FontStyle::Italic)
        });
        Some(FamilyFaces { normal, italic })
    }

    fn load_side(
        &mut self,
        mod_root: &Path,
        family: &str,
        files: &FontFiles,
        style: FontStyle,
    ) -> Vec<Face> {
        let read = |path: &str| -> Option<FontBytes> {
            let path = mod_root.join(path);
            match std::fs::read(&path) {
                Ok(bytes) => Some(Arc::new(bytes)),
                Err(err) => {
                    log::warn!(
                        "[UI] mod font '{family}' file '{}' could not be read ({err}); skipping it",
                        path.display(),
                    );
                    None
                }
            }
        };
        let mut faces = Vec::new();
        match files {
            FontFiles::Single(path) => {
                if let Some(bytes) = read(path) {
                    let face = self.load_whole_file(bytes, style);
                    warn_if_malformed(&face, family, path);
                    faces.extend(face);
                }
            }
            FontFiles::ByWeight(paths) => {
                for (&weight, path) in paths {
                    if let Some(bytes) = read(path) {
                        let face = self.load_face(bytes, style, |_| (weight, weight));
                        warn_if_malformed(&face, family, path);
                        faces.extend(face);
                    }
                }
            }
        }
        faces
    }

    /// A file with no weight key: a variable file draws its whole range, a
    /// static file the weight it declares.
    pub(super) fn load_whole_file(&mut self, bytes: FontBytes, style: FontStyle) -> Option<Face> {
        self.load_face(bytes, style, |declared| {
            declared
                .variable
                .unwrap_or((declared.single, declared.single))
        })
    }

    /// Put one file's first face in the font database under a fresh alias.
    /// `None` when the bytes hold no font the text stack can shape with.
    fn load_face(
        &mut self,
        bytes: FontBytes,
        style: FontStyle,
        weights: impl FnOnce(DeclaredWeights) -> (FontWeight, FontWeight),
    ) -> Option<Face> {
        let mut parsed = fontdb::Database::new();
        let id = parsed
            .load_font_source(fontdb::Source::Binary(bytes.clone()))
            .first()
            .copied()?;
        let mut info = parsed.face(id)?.clone();
        let (lightest, heaviest) = weights(DeclaredWeights {
            variable: weight_axis((*bytes).as_ref(), info.index),
            single: FontWeight::nearest_to(info.weight.0),
        });
        let weight = FontWeight::REGULAR.clamp(lightest, heaviest);

        let alias = format!("postretro-ui-face-{}", self.next_alias);
        self.next_alias += 1;
        info.families = vec![(alias.clone(), fontdb::Language::English_UnitedStates)];
        info.weight = fontdb::Weight(weight.get());
        info.style = match style {
            FontStyle::Normal => fontdb::Style::Normal,
            FontStyle::Italic => fontdb::Style::Italic,
        };
        // Requests always ask for normal width, and the text stack compares
        // width before style.
        info.stretch = fontdb::Stretch::Normal;
        let id = self.cosmic.db_mut().push_face_info(info);
        // The database reads only a file's name tables, so a file damaged past
        // them would otherwise register and then never draw.
        if self
            .cosmic
            .get_font(id, fontdb::Weight(weight.get()))
            .is_none()
        {
            self.cosmic.db_mut().remove_face(id);
            return None;
        }
        Some(Face {
            alias,
            weights: lightest..=heaviest,
            id,
        })
    }
}

fn warn_if_malformed(face: &Option<Face>, family: &str, path: &str) {
    if face.is_none() {
        log::warn!("[UI] mod font '{family}' file '{path}' holds no usable font; skipping it");
    }
}

fn weight_axis(bytes: &[u8], index: u32) -> Option<(FontWeight, FontWeight)> {
    let font = FontRef::from_index(bytes, index).ok()?;
    let axis = font.axes().get_by_tag(Tag::new(b"wght"))?;
    let lightest = FontWeight::nearest_to(axis.min_value().ceil() as u16);
    let heaviest = FontWeight::nearest_to(axis.max_value().floor() as u16);
    (lightest <= heaviest).then_some((lightest, heaviest))
}
