//! Texture sizes as TrenchBroom finds them: the size texture lock wraps a
//! shifted offset by, both when an edit writes one and when `diff` judges
//! whether a moved face's offsets are the ones the lock writes. TrenchBroom
//! wraps by the size of the texture it found, and by one texel when it
//! found none or could not read it.
//!
//! TrenchBroom looks a face's name up as `<content root>/textures/<name>.png`
//! without regard to case and with no other alias, and never finds a name the
//! game config excludes. The compiler's lookup differs (`textures/` strip, `\`
//! reading, one folder deep, nothing excluded); only `check` and the
//! comparison of a prefab with its instances ask for it, through
//! [`TextureSizes::built`] and [`TextureSizes::wraps`].
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use postretro_level_format::content_root::content_root_for_map;

use crate::map::game_config::GameConfig;

/// Width and height in texels; `[1, 1]` for a texture not found.
pub(crate) type Size = [u32; 2];

pub(crate) const NOT_FOUND: Size = [1, 1];

/// Wraps no offset: for a face carried while nothing finds its texture's file,
/// so that it draws as it did once the file is back.
pub(crate) const UNKNOWN: Size = [0, 0];

/// What the offsets of a face wrap by, by the texture it names. The two differ
/// where the build finds a texture that TrenchBroom does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Wraps {
    /// What TrenchBroom and the edit verbs wrap a moved face's by.
    pub(crate) locked: Size,
    /// What offsets apart draw the same in the level.
    pub(crate) drawn: Size,
}

impl Wraps {
    /// The same, where offsets apart are apart if no file says otherwise.
    pub(crate) fn stated(self) -> Self {
        let stated = |size| match size {
            NOT_FOUND => UNKNOWN,
            _ => size,
        };
        Self {
            locked: stated(self.locked),
            drawn: stated(self.drawn),
        }
    }
}

/// One content tree's textures, keyed by lowercased `<collection>/<name>`.
pub(crate) struct TextureSizes {
    files: HashMap<String, PathBuf>,
    read: std::cell::RefCell<HashMap<String, Lookup>>,
}

/// What TrenchBroom's lookup finds for a texture name: a size; no file, or
/// one the game config excludes; or a PNG it cannot read, which it loads as
/// no texture. Both misses wrap offsets by one texel, but an author fixes
/// them in different places, so a caller names each apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lookup {
    Found(Size),
    Missing,
    /// The PNG found, whose size cannot be read.
    Unreadable(PathBuf),
}

impl Lookup {
    /// The size an offset wraps by: one texel unless found.
    pub(crate) fn wrap(&self) -> Size {
        match self {
            Self::Found(size) => *size,
            Self::Missing | Self::Unreadable(_) => NOT_FOUND,
        }
    }

    /// The warning for a texture lock that wraps the offsets of a face
    /// named `texture` by one texel for want of its size; `None` when found.
    /// `move` and linked carries both say it.
    pub(crate) fn wrap_warning(&self, texture: &str) -> Option<String> {
        match self {
            Self::Found(_) => None,
            Self::Missing => Some(format!(
                "texture `{texture}` is not found under the map's textures folder, so its \
                 offsets wrap by 1"
            )),
            Self::Unreadable(path) => Some(format!(
                "texture `{texture}`: {} cannot be read as a PNG, so its offsets wrap by 1",
                path.display()
            )),
        }
    }
}

/// The textures folder TrenchBroom reads for the map at `map`: `textures/`
/// in its content root, so maps that share a root share their sizes. The
/// root comes from the map's absolute path: a bare `t.map` typed inside
/// `maps/` has no grandparent, and the working directory is not its mod.
pub(crate) fn textures_folder(map: &Path) -> PathBuf {
    content_root_for_map(&absolute(map)).join("textures")
}

/// `path` from the root, its parent steps resolved.
pub(crate) fn absolute(path: &Path) -> PathBuf {
    lexically_absolute(path, &std::env::current_dir().unwrap_or_default())
}

impl TextureSizes {
    /// The textures of the content tree the map at `map` belongs to.
    pub(crate) fn for_map(map: &Path) -> Self {
        Self::in_folder(&textures_folder(map))
    }

    pub(crate) fn in_folder(textures: &Path) -> Self {
        let mut files = HashMap::new();
        let mut pending = vec![textures.to_path_buf()];
        let mut seen = std::collections::HashSet::new();
        while let Some(directory) = pending.pop() {
            let Ok(real) = fs::canonicalize(&directory) else {
                continue;
            };
            if !seen.insert(real) {
                continue;
            }
            let Ok(entries) = fs::read_dir(&directory) else {
                continue;
            };
            for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
                if path.is_dir() {
                    pending.push(path);
                    continue;
                }
                let is_png = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("png"));
                let Ok(relative) = path
                    .with_extension("")
                    .strip_prefix(textures)
                    .map(Path::to_path_buf)
                else {
                    continue;
                };
                if is_png {
                    let key: Vec<String> = relative
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
                        .collect();
                    files.entry(key.join("/")).or_insert(path);
                }
            }
        }
        Self {
            files,
            read: std::cell::RefCell::new(HashMap::new()),
        }
    }

    /// Whether TrenchBroom finds a texture named `texture`.
    pub(crate) fn knows(&self, texture: &str) -> bool {
        !GameConfig::get().excludes(texture) && self.files.contains_key(&texture.to_lowercase())
    }

    /// Every texture name the tree holds, lowercased, as TrenchBroom keys them.
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    /// The lowercase key and PNG path TrenchBroom finds for a face named
    /// `texture`, `None` when the game config excludes the name or no file
    /// carries it.
    fn resolve(&self, texture: &str) -> Option<(String, &PathBuf)> {
        if GameConfig::get().excludes(texture) {
            return None;
        }
        let key = texture.to_lowercase();
        let path = self.files.get(&key)?;
        Some((key, path))
    }

    /// The PNG TrenchBroom finds for a face named `texture`, read or not.
    pub(crate) fn file(&self, texture: &str) -> Option<&Path> {
        self.resolve(texture).map(|(_, path)| path.as_path())
    }

    /// The size TrenchBroom wraps a face named `texture` by.
    pub(crate) fn size(&self, texture: &str) -> Size {
        self.lookup(texture).wrap()
    }

    /// What the offsets of a face named `texture` wrap by.
    pub(crate) fn wraps(&self, texture: &str) -> Wraps {
        let locked = self.lookup(texture);
        let drawn = match locked {
            Lookup::Found(size) => size,
            Lookup::Missing | Lookup::Unreadable(_) => self.built(texture).wrap(),
        };
        Wraps {
            locked: locked.wrap(),
            drawn,
        }
    }

    /// What TrenchBroom finds for a face named `texture`. Each PNG is read
    /// once per run.
    pub(crate) fn lookup(&self, texture: &str) -> Lookup {
        match self.resolve(texture) {
            Some((key, path)) => self.read(key, path),
            None => Lookup::Missing,
        }
    }

    /// What the build finds for a face named `texture`: a PNG one folder
    /// under `textures/`, the name read with either slash, a leading
    /// `textures/` or none, and no name excluded.
    pub(crate) fn built(&self, texture: &str) -> Lookup {
        let key = build_key(texture);
        match self.files.get(&key).filter(|_| is_built(&key)) {
            Some(path) => self.read(key, path),
            None => Lookup::Missing,
        }
    }

    /// The PNG a face named `texture` means, at whatever depth it lies.
    pub(crate) fn at_any_depth(&self, texture: &str) -> Option<&Path> {
        self.files.get(&build_key(texture)).map(PathBuf::as_path)
    }

    fn read(&self, key: String, path: &Path) -> Lookup {
        if let Some(found) = self.read.borrow().get(&key) {
            return found.clone();
        }
        let found =
            png_size(path).map_or_else(|| Lookup::Unreadable(path.to_path_buf()), Lookup::Found);
        self.read.borrow_mut().insert(key, found.clone());
        found
    }
}

/// A face's texture name as the build looks it up.
fn build_key(texture: &str) -> String {
    let plain = texture.to_lowercase().replace('\\', "/");
    plain
        .strip_prefix("textures/")
        .unwrap_or(&plain)
        .to_string()
}

/// Whether the build indexes the name: `<collection>/<stem>`, no deeper and
/// no shallower.
pub(crate) fn is_built(name: &str) -> bool {
    name.matches('/').count() == 1
}

/// `path` against `working` when relative, with `.` dropped and each `..`
/// taking off the component before it, so `../e1m1.map` typed in
/// `mod/maps/sub/` roots at `mod`, the folder TrenchBroom reads, though the
/// compiler, which takes parents of the path as typed, would not. By text,
/// never through the file system, so a symlink stays as typed.
/// `std::path::absolute` keeps `..` on Unix, and the content root takes
/// parents by text.
fn lexically_absolute(path: &Path, working: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in working.join(path).components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                // `..` at the root stays at the root.
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => out.push(".."),
            },
            other => out.push(other),
        }
    }
    out
}

/// A PNG's width and height from its header; `None` when it cannot be
/// read, which TrenchBroom also fails to load.
fn png_size(path: &Path) -> Option<Size> {
    let file = fs::File::open(path).ok()?;
    let reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .ok()?;
    let info = reader.info();
    (info.width > 0 && info.height > 0).then_some([info.width, info.height])
}

/// Per axis, the greatest common divisor of two sizes: the wrap both of two
/// content trees agree on.
pub(crate) fn common(a: Size, b: Size) -> Size {
    fn gcd(mut a: u32, mut b: u32) -> u32 {
        while b != 0 {
            (a, b) = (b, a % b);
        }
        a.max(1)
    }
    [gcd(a[0], b[0]), gcd(a[1], b[1])]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png(path: &Path, width: u32, height: u32) {
        fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        let file = fs::File::create(path).expect("a png");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("a header");
        writer
            .write_image_data(&vec![0; (width * height) as usize])
            .expect("pixels");
    }

    #[test]
    fn sizes_follow_trenchbroom_lookup() {
        let directory = tempfile::tempdir().expect("a temp dir");
        let root = directory.path();
        write_png(&root.join("textures/metal/Crate.png"), 64, 32);
        write_png(&root.join("textures/metal/crate_n.png"), 64, 32);
        let sizes = TextureSizes::for_map(&root.join("maps/a.map"));
        assert_eq!(sizes.size("metal/crate"), [64, 32]);
        assert_eq!(sizes.size("METAL/CRATE"), [64, 32]);
        // No bare-stem alias, no `textures/` strip, no surface maps.
        assert_eq!(sizes.size("crate"), NOT_FOUND);
        assert_eq!(sizes.size("textures/metal/crate"), NOT_FOUND);
        assert_eq!(sizes.size("metal/crate_n"), NOT_FOUND);
        assert_eq!(sizes.size("metal/missing"), NOT_FOUND);
        // The build finds the name with a prefix, a `\\` or a suffix.
        for (texture, drawn) in [
            ("metal/crate", [64, 32]),
            ("textures/metal/crate", [64, 32]),
            ("Metal\\Crate", [64, 32]),
            ("metal/crate_n", [64, 32]),
            ("crate", NOT_FOUND),
            ("metal/missing", NOT_FOUND),
        ] {
            let locked = sizes.size(texture);
            assert_eq!(sizes.wraps(texture), Wraps { locked, drawn }, "{texture}");
        }
    }

    /// A PNG found whose size cannot be read wraps by one
    /// texel, as a missing one does, but is named apart, by its file.
    #[test]
    fn lookup_tells_found_missing_and_unreadable_apart() {
        let directory = tempfile::tempdir().expect("a temp dir");
        let root = directory.path();
        write_png(&root.join("textures/metal/crate.png"), 64, 32);
        let garbage = root.join("textures/metal/torn.png");
        fs::write(&garbage, b"\x89PNG not really").expect("a file");
        let sizes = TextureSizes::for_map(&root.join("maps/a.map"));

        assert_eq!(sizes.lookup("metal/crate"), Lookup::Found([64, 32]));
        assert_eq!(sizes.lookup("metal/missing"), Lookup::Missing);
        let torn = sizes.lookup("Metal/Torn");
        assert!(
            matches!(&torn, Lookup::Unreadable(path) if path.ends_with("textures/metal/torn.png")),
            "{torn:?}"
        );
        assert_eq!(sizes.size("metal/torn"), NOT_FOUND);
        assert_eq!(torn.wrap(), NOT_FOUND);
        assert!(
            sizes
                .lookup("metal/crate")
                .wrap_warning("metal/crate")
                .is_none()
        );
        let warning = torn.wrap_warning("metal/torn").expect("a warning");
        assert!(
            warning.contains("torn.png cannot be read as a PNG"),
            "{warning}"
        );
    }

    // Regression: `diff ../e1m1.map` run from `mod/maps/sub/` rooted at
    // `mod/maps/sub`, since `..` stayed in the path the root is taken from.
    #[test]
    fn lexically_absolute_resolves_parent_steps_before_the_content_root() {
        let working = Path::new("/work/mod/maps/sub");
        let map = lexically_absolute(Path::new("../e1m1.map"), working);
        assert_eq!(map, Path::new("/work/mod/maps/e1m1.map"));
        assert_eq!(content_root_for_map(&map), Path::new("/work/mod"));
        assert_eq!(
            lexically_absolute(Path::new("./x/../../../e1m1.map"), working),
            Path::new("/work/mod/e1m1.map")
        );
        assert_eq!(
            lexically_absolute(Path::new("/a/../../b.map"), working),
            Path::new("/b.map")
        );
    }

    #[test]
    fn two_trees_agree_on_their_common_divisor() {
        assert_eq!(common([64, 64], [48, 48]), [16, 16]);
        assert_eq!(common([64, 32], NOT_FOUND), [1, 1]);
    }
}
