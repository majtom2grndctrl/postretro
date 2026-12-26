// One read of a mod's skies for a running level: the compiler's check and assembly, or why the sky stays.
// See: context/plans/in-progress/living-sky/index.md (Decisions, Authoring)

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use postretro_level_format::coded_plane::BlockCodec;
use postretro_level_format::sky::SkySection;
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::sky_module::evaluate_sky_module;
use postretro_sky::place::reach_warnings;
use postretro_sky::{ModTextures, SkyDocument, assemble, image_files, sky_module};

use super::place::place;

const MODULES: [&str; 2] = ["skies.ts", "skies.luau"];

/// Directories under a mod root that hold no script a sky module imports.
const NO_SCRIPTS: [&str; 5] = ["textures", "models", "sounds", "maps", "node_modules"];

const REBUILD: &str =
    "the level's baked sunlight no longer matches: rebuild the map with prl-build";

const KEPT: &str = "the running sky stays as it was";

pub(super) fn has_sky_module(mod_root: &Path) -> bool {
    MODULES.iter().any(|name| mod_root.join(name).is_file())
}

/// What a preview keeps of the level it runs beside.
#[derive(Debug, Clone, Default)]
pub(super) struct PreviewLevel {
    /// The level's skies as it was built, their images gone. Empty for a level
    /// with none.
    baked: SkySection,
    /// Per sky of `baked`: the corners of the faces that wear it.
    corners: Vec<Vec<[f32; 3]>>,
}

impl PreviewLevel {
    pub(super) fn of(world: &LevelWorld) -> Self {
        let Some(sky) = &world.sky else {
            return Self::default();
        };
        let baked = SkySection {
            controls: sky.controls.clone(),
            skies: sky.skies.clone(),
            images: Vec::new(),
            textures: sky.textures.clone(),
        };
        let mut corners = vec![Vec::new(); baked.skies.len()];
        for leaf in &world.bvh.leaves {
            let worn = baked
                .textures
                .iter()
                .find(|worn| worn.texture == leaf.material_bucket_id);
            let Some(held) = worn.and_then(|worn| corners.get_mut(usize::from(worn.sky))) else {
                continue;
            };
            let first = leaf.index_offset as usize;
            let indices = &world.indices[first..first + leaf.index_count as usize];
            held.extend(
                indices
                    .iter()
                    .map(|&index| world.vertices[index as usize].position),
            );
        }
        Self { baked, corners }
    }

    /// A level and nothing of its faces.
    #[cfg(test)]
    pub(super) fn holding(baked: SkySection) -> Self {
        let corners = vec![Vec::new(); baked.skies.len()];
        Self { baked, corners }
    }

    pub(super) fn shows_a_sky(&self) -> bool {
        !self.baked.skies.is_empty()
    }
}

/// What a read gives the frame loop.
#[derive(Debug, Default)]
pub(super) struct SkyRead {
    /// The level's skies as they are saved now; `None` where the running ones
    /// stay.
    pub(super) section: Option<SkySection>,
    pub(super) warnings: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Reader {
    mod_root: PathBuf,
    level: PreviewLevel,
    /// The mod's skies whose values the last read accepted.
    sound: Option<BTreeSet<String>>,
    scripts: BTreeSet<PathBuf>,
    images: BTreeSet<PathBuf>,
    /// The module could not be evaluated, so what it imports is not known.
    unread: bool,
}

impl Reader {
    pub(super) fn new(mod_root: PathBuf, level: PreviewLevel) -> Self {
        Self {
            mod_root,
            level,
            sound: None,
            scripts: BTreeSet::new(),
            images: BTreeSet::new(),
            unread: false,
        }
    }

    /// Every file a save of which can change the next read, there or not.
    pub(super) fn watched(&self) -> BTreeSet<PathBuf> {
        let mut files: BTreeSet<PathBuf> =
            MODULES.map(|name| self.mod_root.join(name)).into_iter().collect();
        files.extend(self.scripts.iter().cloned());
        files.extend(self.images.iter().cloned());
        if self.unread {
            // The fix may be in a file the last good read never imported.
            add_scripts(&self.mod_root, &mut files);
        }
        files
    }

    pub(super) fn read(&mut self) -> SkyRead {
        let module = match sky_module(&self.mod_root) {
            Ok(Some(module)) => module,
            _ => self.mod_root.clone(),
        };
        let module = module.display().to_string();
        let held: Vec<String> = self
            .level
            .baked
            .skies
            .iter()
            .map(|sky| sky.name.clone())
            .collect();

        let document = match evaluate_sky_module(&self.mod_root) {
            Ok(Some(read)) => {
                self.scripts.extend(read.dependencies);
                Some(read.document)
            }
            Ok(None) => None,
            Err(error) => {
                self.unread = true;
                return SkyRead {
                    section: None,
                    warnings: vec![format!("{module}: {error}; {KEPT}")],
                };
            }
        };
        self.unread = false;
        let Some(document) = document else {
            let mut warnings = Vec::new();
            if !held.is_empty() {
                warnings.push(format!(
                    "{module}: there is no skies.ts or skies.luau; {KEPT}"
                ));
                warnings.extend(held.iter().map(|name| lost(name)));
            }
            return SkyRead {
                section: None,
                warnings,
            };
        };

        let (every, _) = document.check(|_| true);
        let textures = self.mod_root.join("textures");
        self.images.extend(
            image_files(&every)
                .into_iter()
                .map(|name| textures.join(format!("{name}.png"))),
        );
        let sound: BTreeSet<String> = every
            .into_iter()
            .map(|sky| sky.descriptor.name)
            .collect();
        let mut warnings = self.gained(&sound, &held);
        self.sound = Some(sound);

        let section = (!held.is_empty())
            .then(|| self.assembled(&document, &held, &module, &mut warnings))
            .flatten();
        SkyRead { section, warnings }
    }

    /// A sky that could not bake before and can now may give a texture its sky,
    /// which only a rebuild does.
    fn gained(&self, sound: &BTreeSet<String>, held: &[String]) -> Vec<String> {
        let Some(before) = &self.sound else {
            return Vec::new();
        };
        sound
            .difference(before)
            .filter(|name| !held.contains(name))
            .map(|name| {
                format!(
                    "the mod's sky '{name}' can bake now. A texture of this level that names it \
                     gains its sky only by a rebuild, and then {REBUILD}"
                )
            })
            .collect()
    }

    /// The level's skies from `document`, or `None` with the reason in
    /// `warnings`: a save the build would drop anything of leaves the running
    /// sky alone.
    fn assembled(
        &self,
        document: &SkyDocument,
        held: &[String],
        module: &str,
        warnings: &mut Vec<String>,
    ) -> Option<SkySection> {
        let (checked, said) = document.check(|name| held.iter().any(|held| held == name));
        warnings.extend(said.iter().map(|warning| format!("{module}: {warning}")));
        let textures = ModTextures(self.mod_root.join("textures"));
        let assembled = assemble(&checked, &textures, BlockCodec::Raw);
        warnings.extend(
            assembled
                .warnings
                .iter()
                .map(|warning| format!("{module}: {warning}")),
        );

        let gone: Vec<&String> = held
            .iter()
            .filter(|name| !assembled.section.skies.iter().any(|sky| &sky.name == *name))
            .collect();
        let dropped = assembled.skies.iter().any(|sky| sky.dropped_layers > 0);
        if !gone.is_empty() || dropped {
            warnings.extend(gone.iter().map(|name| lost(name)));
            warnings.push(format!("{module}: {KEPT} until a save drops nothing"));
            return None;
        }

        let section = match place(assembled.section, &self.level.baked) {
            Ok(section) => section,
            Err(reason) => {
                warnings.push(format!("{module}: {reason}; {KEPT}"));
                return None;
            }
        };
        for (sky, said) in section.skies.iter().zip(&assembled.skies) {
            let baked = self.level.baked.skies.iter();
            let corners = baked
                .zip(&self.level.corners)
                .find(|(held, _)| held.name == sky.name);
            if let Some((_, corners)) = corners {
                let reach = reach_warnings(sky, &said.layers, corners);
                warnings.extend(reach.iter().map(|warning| format!("{module}: {warning}")));
            }
        }
        Some(section)
    }
}

/// What the next build makes of a sky the level shows and the mod no longer
/// bakes.
fn lost(name: &str) -> String {
    format!(
        "sky '{name}' would not bake, so the next build draws its textures as walls that block \
         the sun, and {REBUILD}"
    )
}

fn add_scripts(directory: &Path, files: &mut BTreeSet<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            if !name.starts_with('.') && !NO_SCRIPTS.contains(&&*name) {
                add_scripts(&path, files);
            }
        } else if name.ends_with(".ts") || name.ends_with(".luau") {
            files.insert(path);
        }
    }
}
