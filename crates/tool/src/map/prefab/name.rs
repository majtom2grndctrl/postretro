//! The names that outlive a run: a prefab's file, and the group name that
//! makes a group its instance.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::Path;

use super::digest::Version;

/// What a prefab's file name ends in, after the prefab's own.
pub(crate) const EXTENSION: &str = ".prefab.map";

/// The folder of a mod that holds its prefabs.
pub(crate) const FOLDER: &str = "prefabs";

/// What an instance's `_tb_name` says: `prefab:<name>@<version>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstanceName {
    pub(crate) prefab: String,
    pub(crate) stamp: Stamp,
}

/// What stands for the version in an instance's name, by who wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stamp {
    /// This tool, by the method it uses now.
    Tool(Version),
    /// This tool by another method, whose versions it does not read.
    OtherMethod,
    /// The project, before it used this tool: a number of its own, or none.
    Project,
}

impl Stamp {
    fn read(text: &str) -> Self {
        let digit = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
        match (Version::read(text), text.as_bytes()) {
            (Some(version), _) => Self::Tool(version),
            (None, [method, digits @ ..])
                if method.is_ascii_lowercase()
                    && digits.len() == 8
                    && digits.iter().copied().all(digit) =>
            {
                Self::OtherMethod
            }
            _ => Self::Project,
        }
    }

    pub(crate) fn version(self) -> Option<Version> {
        match self {
            Self::Tool(version) => Some(version),
            Self::OtherMethod | Self::Project => None,
        }
    }
}

impl InstanceName {
    /// `None` for a name that names no prefab. The rest reads as the
    /// compiler's `name_scope::authored_group_name` reads it.
    pub(crate) fn read(raw: &str) -> Option<Self> {
        let named = raw.trim().strip_prefix("prefab:")?;
        let (prefab, version) = named.rsplit_once('@').unwrap_or((named, ""));
        let prefab = prefab.trim();
        (!prefab.is_empty()).then(|| Self {
            prefab: prefab.to_string(),
            stamp: Stamp::read(version),
        })
    }

    pub(crate) fn version(&self) -> Option<Version> {
        self.stamp.version()
    }
}

/// Every prefab the map `text` names an instance of, sorted, each once. It
/// reads lines alone, for a run that asks a whole mod.
pub(crate) fn named_in(text: &str) -> Vec<String> {
    let value = |line: &str| {
        let held = line.trim_start().strip_prefix("\"_tb_name\"")?;
        let held = held.trim().strip_prefix('"')?.strip_suffix('"')?;
        Some(InstanceName::read(held)?.prefab)
    };
    let mut names: Vec<String> = text.lines().filter_map(value).collect();
    names.sort_unstable();
    names.dedup();
    names
}

/// Whether a prefab may be called `name`: what every file system, shell and
/// recipe takes as it is, and not the name the compiler reads as none.
pub(crate) fn is_allowed(name: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    !name.is_empty() && name.bytes().all(plain) && name != "Unnamed"
}

/// `name` with `_` for each character a prefab's name does not take.
pub(crate) fn plain(name: &str) -> String {
    let taken = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let taken = |c: char| if taken(c) { c } else { '_' };
    name.chars().map(taken).collect()
}

/// The prefab the map at `path` is the file of; `None` for any other map.
/// `path` is absolute.
pub(super) fn of_file(path: &Path) -> Option<String> {
    let within = path.parent()?.file_name()? == FOLDER;
    let name = path.file_name()?.to_str()?.strip_suffix(EXTENSION)?;
    (within && !name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_name_reads_as_the_compiler_reads_it() {
        use postretro_level_compiler::name_scope::authored_group_name;
        for raw in [
            "prefab:lamp@a00f3e2d3",
            " prefab:lamp@a00f3e2d3 ",
            "prefab:lamp",
            "prefab:lamp@b1",
            "prefab:a@b@a00f3e2d3",
            "prefab: lamp @x",
        ] {
            let read = InstanceName::read(raw).map(|name| name.prefab);
            assert_eq!(read, authored_group_name(raw), "{raw:?}");
        }
        for raw in [
            "hall lamp",
            "Prefab:lamp@a00f3e2d3",
            "prefab:",
            "prefab:@a00f3e2d3",
        ] {
            assert_eq!(InstanceName::read(raw), None, "{raw:?}");
        }
        let stamp = |raw| InstanceName::read(raw).expect("an instance").stamp;
        let own = stamp("prefab:lamp@a00f3e2d3");
        assert!(matches!(own, Stamp::Tool(_)), "{own:?}");
        assert_eq!(stamp("prefab:lamp@b00f3e2d3"), Stamp::OtherMethod);
        for raw in [
            "prefab:lamp",
            "prefab:lamp@2",
            "prefab:lamp@b1",
            "prefab:lamp@A00F3E2D3",
        ] {
            assert_eq!(stamp(raw), Stamp::Project, "{raw}");
        }
    }

    #[test]
    fn a_maps_text_names_its_prefabs_once_each() {
        let text = "{\n\"_tb_name\" \"prefab:lamp@a00f3e2d3\"\r\n\"_tb_name\" \"hall lamp\"\n\
                    \"_tb_name\"  \"prefab:door\" \n\"_tb_name\" \"prefab:lamp@b1\"\n\
                    \"note\" \"prefab:no@a00f3e2d3\"\n}";
        assert_eq!(named_in(text), ["door", "lamp"]);
    }

    #[test]
    fn a_prefab_file_is_one_in_the_folder_with_the_ending() {
        let name = |path: &str| of_file(Path::new(path));
        assert_eq!(
            name("/mod/prefabs/lamp.prefab.map").as_deref(),
            Some("lamp")
        );
        assert_eq!(name("/mod/maps/lamp.prefab.map"), None);
        assert_eq!(name("/mod/prefabs/lamp.map"), None);
        assert_eq!(name("/mod/prefabs/.prefab.map"), None);
    }
}
