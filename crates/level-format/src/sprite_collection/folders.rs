// Finding sprite collections by name: letter case never counts, and an earlier
// texture root's folder stands in for a later one's of the same name.
// See: context/lib/resource_management.md §1.3

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::{CaseClash, SpriteCollection, SpriteSlot};

/// How far below a texture root a collection is looked for. Ends the walk of a
/// folder linked into itself.
const MAX_FOLDER_DEPTH: usize = 16;

/// The one spelling of a sprite name: lowercase, `/` between folders.
pub fn canonical_sprite_name(name: &str) -> String {
    name.to_lowercase().replace('\\', "/")
}

/// Whether `name` is the path of one image under a texture root, which is never
/// baked, and not the name of a collection.
pub fn is_loose_sprite(name: &str) -> bool {
    canonical_sprite_name(name).ends_with(".png")
}

/// The collection `name` names, from the first of `texture_roots` whose folder
/// holds a diffuse frame. A folder without one hides nothing in a later root.
pub fn find_sprite_collection(
    texture_roots: &[impl AsRef<Path>],
    name: &str,
) -> Option<SpriteCollection> {
    let name = canonical_sprite_name(name);
    texture_roots.iter().find_map(|root| {
        let folder = find_folder(root.as_ref(), &name)?;
        read_collection(&name, &Folder::read(&folder)?)
    })
}

/// Every collection under one texture root.
#[derive(Debug, Default)]
pub struct SpriteRootListing {
    /// In name order.
    pub collections: Vec<SpriteCollection>,
    /// Folders passed over for one of the same name.
    pub folder_clashes: Vec<CaseClash>,
}

/// Lists every collection under `texture_root`, at any depth. A root that is
/// not there lists none.
pub fn list_sprite_root(texture_root: &Path) -> SpriteRootListing {
    let mut listing = SpriteRootListing::default();
    if let Some(root) = Folder::read(texture_root) {
        list_subfolders(&root, "", 1, &mut listing);
    }
    listing
        .collections
        .sort_by(|left, right| left.name.cmp(&right.name));
    listing
}

/// Why a sprite name finds no collection. Displays as the end of a sentence
/// that opens with the name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpriteNameFault {
    /// The folder is there and holds no diffuse frame. `frame` is the file name
    /// its first would have.
    NoFrames { folder: PathBuf, frame: String },
    /// No texture root has the folder. `nearest` is the collection spelled most
    /// like it, when there is any.
    NoFolder { nearest: Option<String> },
}

impl fmt::Display for SpriteNameFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFrames { folder, frame } => write!(
                f,
                "names the folder {}, which holds no frame named like {frame}",
                folder.display()
            ),
            Self::NoFolder {
                nearest: Some(nearest),
            } => write!(f, "names no sprite folder; the nearest is \"{nearest}\""),
            Self::NoFolder { nearest: None } => {
                write!(f, "names no sprite folder, and there are none")
            }
        }
    }
}

/// What is wrong with `name`, or `None` when [`find_sprite_collection`] finds
/// it. A miss lists every root, so this is for load-time checks.
pub fn sprite_name_fault(
    texture_roots: &[impl AsRef<Path>],
    name: &str,
) -> Option<SpriteNameFault> {
    if find_sprite_collection(texture_roots, name).is_some() {
        return None;
    }
    let name = canonical_sprite_name(name);
    let folder = texture_roots
        .iter()
        .find_map(|root| find_folder(root.as_ref(), &name));
    if let Some(folder) = folder {
        let frame = format!("{}_00.png", last_component(&name));
        return Some(SpriteNameFault::NoFrames { folder, frame });
    }
    let nearest = texture_roots
        .iter()
        .flat_map(|root| list_sprite_root(root.as_ref()).collections)
        .map(|collection| (name_distance(&name, &collection.name), collection.name))
        .min()
        .map(|(_, nearest)| nearest);
    Some(SpriteNameFault::NoFolder { nearest })
}

/// One folder's subfolders and PNG files by lowercase name. The paths under one
/// name differ by case alone; the first is the one used.
#[derive(Default)]
struct Folder {
    subfolders: BTreeMap<String, Vec<PathBuf>>,
    images: BTreeMap<String, Vec<PathBuf>>,
}

impl Folder {
    fn read(folder: &Path) -> Option<Self> {
        let mut paths: Vec<PathBuf> = fs::read_dir(folder)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .collect();
        paths.sort_by(|left, right| left.file_name().cmp(&right.file_name()));

        let mut read = Self::default();
        for path in paths {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let name = name.to_lowercase();
            if path.is_dir() {
                read.subfolders.entry(name).or_default().push(path);
            } else if name.ends_with(".png") {
                read.images.entry(name).or_default().push(path);
            }
        }
        Some(read)
    }
}

fn find_folder(root: &Path, canonical_name: &str) -> Option<PathBuf> {
    if canonical_name.split('/').count() > MAX_FOLDER_DEPTH {
        return None;
    }
    canonical_name
        .split('/')
        .try_fold(root.to_path_buf(), |folder, component| {
            Folder::read(&folder)?
                .subfolders
                .remove(component)?
                .into_iter()
                .next()
        })
}

fn list_subfolders(folder: &Folder, prefix: &str, depth: usize, listing: &mut SpriteRootListing) {
    for (component, paths) in &folder.subfolders {
        listing.folder_clashes.extend(clashes(paths));
        let Some(subfolder) = Folder::read(&paths[0]) else {
            continue;
        };
        let name = format!("{prefix}{component}");
        listing
            .collections
            .extend(read_collection(&name, &subfolder));
        if depth < MAX_FOLDER_DEPTH {
            list_subfolders(&subfolder, &format!("{name}/"), depth + 1, listing);
        }
    }
}

fn read_collection(canonical_name: &str, folder: &Folder) -> Option<SpriteCollection> {
    let mut slots: [Vec<(u32, PathBuf)>; 3] = Default::default();
    let mut frame_clashes = Vec::new();
    for (file_name, paths) in &folder.images {
        let Some((slot, number)) = parse_frame_name(file_name, last_component(canonical_name))
        else {
            continue;
        };
        slots[slot as usize].push((number, paths[0].clone()));
        frame_clashes.extend(clashes(paths));
    }
    let [diffuse, spec, normal] = slots.map(|mut frames| {
        // Stable, so frames of one number stay in file-name order.
        frames.sort_by_key(|(number, _)| *number);
        frames.into_iter().map(|(_, path)| path).collect::<Vec<_>>()
    });
    (!diffuse.is_empty()).then(|| SpriteCollection {
        name: canonical_name.to_string(),
        diffuse,
        spec,
        normal,
        clashes: frame_clashes,
    })
}

/// The slot and frame number of a lowercase file name in the folder
/// `folder_name`. The number is a plain unsigned integer.
fn parse_frame_name(file_name: &str, folder_name: &str) -> Option<(SpriteSlot, u32)> {
    let suffix = file_name
        .strip_suffix(".png")?
        .strip_prefix(folder_name)?
        .strip_prefix('_')?;
    [SpriteSlot::Diffuse, SpriteSlot::Spec, SpriteSlot::Normal]
        .into_iter()
        .find_map(|slot| {
            let number = suffix.strip_suffix(slot.stem_suffix())?.parse().ok()?;
            Some((slot, number))
        })
}

fn clashes(same_name: &[PathBuf]) -> impl Iterator<Item = CaseClash> + '_ {
    same_name.iter().skip(1).map(move |ignored| CaseClash {
        used: same_name[0].clone(),
        ignored: ignored.clone(),
    })
}

fn last_component(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// Edits that turn one name into the other. A right folder under the wrong
/// parent costs one.
fn name_distance(left: &str, right: &str) -> usize {
    let last = edit_distance(last_component(left), last_component(right));
    edit_distance(left, right).min(last + 1)
}

fn edit_distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (index, left_char) in left.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = index + 1;
        for (column, right_char) in right.iter().enumerate() {
            let replaced = diagonal + usize::from(left_char != *right_char);
            diagonal = row[column + 1];
            row[column + 1] = replaced.min(diagonal + 1).min(row[column] + 1);
        }
    }
    row[right.len()]
}
