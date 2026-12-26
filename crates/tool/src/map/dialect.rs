//! The map format a file's faces state their texture alignment in: Standard
//! or Valve 220, and which of them a map takes.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::document::Document;
use super::view::WORLDSPAWN;

/// The worldspawn key a Valve 220 map carries.
pub(crate) const VERSION_KEY: &str = "mapversion";
/// Its value in a Valve 220 map.
pub(crate) const VALVE_VERSION: &str = "220";

/// How a map states texture alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    /// Offsets, rotation and scales; the axes follow the face normal.
    Standard,
    /// Valve 220: the texture axes written on the line.
    Valve,
}

impl Dialect {
    /// The name TrenchBroom's `// Format:` line gives it.
    pub(crate) fn header_name(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Valve => "Valve",
        }
    }

    /// The dialect a new face of `document` takes: the one most of its faces
    /// use, Standard on an even split. A map with no face takes the format
    /// its header states, then its `mapversion`, then Valve 220. The error
    /// names a stated format this tool does not write.
    pub(crate) fn of(document: &Document) -> Result<Self, String> {
        let (mut valve, mut standard) = (0usize, 0usize);
        for face in document
            .entities
            .iter()
            .flat_map(|entity| &entity.brushes)
            .flat_map(|brush| &brush.faces)
        {
            if face.surface.states_axes() {
                valve += 1;
            } else {
                standard += 1;
            }
        }
        if valve + standard == 0 {
            return Self::stated(document);
        }
        Ok(if valve > standard {
            Self::Valve
        } else {
            Self::Standard
        })
    }

    fn stated(document: &Document) -> Result<Self, String> {
        // TrenchBroom reads the format from line 2 only; here a comment above
        // the header does not hide it.
        let header = document
            .entities
            .first()
            .into_iter()
            .flat_map(|entity| entity.lead.lines())
            .find_map(|line| line.trim().strip_prefix("// Format:"))
            .map(str::trim);
        if let Some(name) = header {
            return [Self::Valve, Self::Standard]
                .into_iter()
                .find(|dialect| dialect.header_name() == name)
                .ok_or_else(|| {
                    format!(
                        "the map has no face, and its header states format `{name}`, which this \
                         tool does not write: change that line to `// Format: Valve` or \
                         `// Format: Standard`"
                    )
                });
        }
        let version = document
            .entities
            .iter()
            .find(|entity| entity.classname() == WORLDSPAWN)
            .and_then(|entity| entity.property(VERSION_KEY))
            .map(str::trim);
        match version {
            None | Some(VALVE_VERSION) => Ok(Self::Valve),
            Some(other) => Err(format!(
                "the map has no face, and worldspawn's {VERSION_KEY} is `{other}`, a format this \
                 tool does not write; `postretro map unset <map> worldspawn {VERSION_KEY}` \
                 leaves the map Valve 220"
            )),
        }
    }
}
