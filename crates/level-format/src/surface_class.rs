// SurfaceClass PRL section (ID 64): how each texture draws, and a see-through
// one's shot and sight rules.
// See: context/lib/build_pipeline.md §PRL section IDs · resource_management.md §4.8, §4.9

use crate::lightmap::{eof, invalid};

/// Section-internal format epoch; any other version is refused as stale.
pub const SURFACE_CLASS_VERSION: u16 = 2;

const SHOTS_PASS: u8 = 1 << 0;
const SIGHT_PASS: u8 = 1 << 1;

const HEADER_BYTES: usize = 2 + 4;
const TEXTURE_RECORD_BYTES: usize = 2;

/// How a texture draws, and whether the brush wearing it is see-through.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SurfaceClass {
    #[default]
    Opaque,
    /// Alpha-tested: a texel is there or it is a hole.
    Cutout,
    /// Blended by texel alpha.
    Translucent,
    /// Shows the sky its texture names. A wall in every other way.
    Sky,
}

/// What a surface does to a line that meets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SurfaceRule {
    Pass,
    Stop,
}

/// The rules only a see-through texture carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SeeThroughRules {
    /// Read by every damage path.
    pub shots: SurfaceRule,
    /// Read by every perception path.
    pub sight: SurfaceRule,
}

impl SeeThroughRules {
    pub const CUTOUT_DEFAULT: Self = Self {
        shots: SurfaceRule::Pass,
        sight: SurfaceRule::Pass,
    };
    pub const TRANSLUCENT_DEFAULT: Self = Self {
        shots: SurfaceRule::Stop,
        sight: SurfaceRule::Pass,
    };
}

/// One texture's class with its rules, index-aligned with TextureNames. An
/// opaque texture or a sky stops everything, so it has no rule to hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TextureSurface {
    #[default]
    Opaque,
    Cutout(SeeThroughRules),
    Translucent(SeeThroughRules),
    Sky,
}

impl TextureSurface {
    /// `class` with the rules it takes when no author key overrides them.
    pub fn with_default_rules(class: SurfaceClass) -> Self {
        match class {
            SurfaceClass::Opaque => Self::Opaque,
            SurfaceClass::Cutout => Self::Cutout(SeeThroughRules::CUTOUT_DEFAULT),
            SurfaceClass::Translucent => Self::Translucent(SeeThroughRules::TRANSLUCENT_DEFAULT),
            SurfaceClass::Sky => Self::Sky,
        }
    }

    pub fn class(self) -> SurfaceClass {
        match self {
            Self::Opaque => SurfaceClass::Opaque,
            Self::Cutout(_) => SurfaceClass::Cutout,
            Self::Translucent(_) => SurfaceClass::Translucent,
            Self::Sky => SurfaceClass::Sky,
        }
    }

    /// Whether a brush wearing it leaves the solid world. A sky does not: its
    /// brush still seals and buries.
    pub fn is_see_through(self) -> bool {
        match self {
            Self::Opaque | Self::Sky => false,
            Self::Cutout(_) | Self::Translucent(_) => true,
        }
    }

    pub fn shots(self) -> SurfaceRule {
        match self {
            Self::Opaque | Self::Sky => SurfaceRule::Stop,
            Self::Cutout(rules) | Self::Translucent(rules) => rules.shots,
        }
    }

    pub fn sight(self) -> SurfaceRule {
        match self {
            Self::Opaque | Self::Sky => SurfaceRule::Stop,
            Self::Cutout(rules) | Self::Translucent(rules) => rules.sight,
        }
    }

    fn to_wire(self) -> [u8; TEXTURE_RECORD_BYTES] {
        let class = match self.class() {
            SurfaceClass::Opaque => 0,
            SurfaceClass::Cutout => 1,
            SurfaceClass::Translucent => 2,
            SurfaceClass::Sky => 3,
        };
        let bit = |rule, mask| if rule == SurfaceRule::Pass { mask } else { 0 };
        [
            class,
            bit(self.shots(), SHOTS_PASS) | bit(self.sight(), SIGHT_PASS),
        ]
    }

    fn from_wire(index: usize, class: u8, rules: u8) -> crate::Result<Self> {
        if rules & !(SHOTS_PASS | SIGHT_PASS) != 0 {
            return Err(invalid(format!(
                "SurfaceClass texture {index} rules {rules:#04x} set an unused bit"
            )));
        }
        let rule = |mask| {
            if rules & mask != 0 {
                SurfaceRule::Pass
            } else {
                SurfaceRule::Stop
            }
        };
        let see_through = SeeThroughRules {
            shots: rule(SHOTS_PASS),
            sight: rule(SIGHT_PASS),
        };
        match class {
            0 | 3 if rules != 0 => Err(invalid(format!(
                "SurfaceClass texture {index} class {class} stops everything but holds rule bits \
                 {rules:#04x}"
            ))),
            0 => Ok(Self::Opaque),
            1 => Ok(Self::Cutout(see_through)),
            2 => Ok(Self::Translucent(see_through)),
            3 => Ok(Self::Sky),
            _ => Err(invalid(format!(
                "SurfaceClass texture {index} class {class} is unknown; the last class is 3"
            ))),
        }
    }
}

/// SurfaceClass PRL section. Every map emits it; a level without it is stale.
///
/// On-disk layout (little-endian):
///   u16  version (SURFACE_CLASS_VERSION)
///   u32  texture_count (= TextureNames count)
///   repeat texture_count:
///     u8   class: 0 opaque, 1 cutout, 2 translucent, 3 sky
///     u8   rules: bit 0 shots pass, bit 1 sight passes; 0 when opaque or sky
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SurfaceClassSection {
    pub textures: Vec<TextureSurface>,
}

impl SurfaceClassSection {
    /// `texture_count` opaque textures: what a map with nothing see-through
    /// writes.
    pub fn opaque(texture_count: usize) -> Self {
        Self {
            textures: vec![TextureSurface::Opaque; texture_count],
        }
    }

    /// The surface of texture `index`; opaque past the table, as for a face
    /// with no texture.
    pub fn texture(&self, index: usize) -> TextureSurface {
        self.textures.get(index).copied().unwrap_or_default()
    }

    /// The textures that wear a sky, ascending.
    pub fn sky_textures(&self) -> impl Iterator<Item = u32> + Clone + '_ {
        (0..)
            .zip(&self.textures)
            .filter(|(_, surface)| surface.class() == SurfaceClass::Sky)
            .map(|(index, _)| index)
    }

    pub fn byte_len(&self) -> usize {
        HEADER_BYTES + self.textures.len() * TEXTURE_RECORD_BYTES
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(self.byte_len());
        buf.extend_from_slice(&SURFACE_CLASS_VERSION.to_le_bytes());
        buf.extend_from_slice(&(self.textures.len() as u32).to_le_bytes());
        for texture in &self.textures {
            buf.extend_from_slice(&texture.to_wire());
        }
        buf
    }

    /// Decodes and checks everything that needs no other section. The count
    /// against TextureNames: [`Self::validate_against_level`].
    pub fn from_bytes(data: &[u8]) -> crate::Result<Self> {
        let [v0, v1, rest @ ..] = data else {
            return Err(eof("SurfaceClass section truncated at version"));
        };
        let version = u16::from_le_bytes([*v0, *v1]);
        if version != SURFACE_CLASS_VERSION {
            return Err(invalid(format!(
                "SurfaceClass version {version} is unknown; this build reads version \
                 {SURFACE_CLASS_VERSION}; re-bake the level"
            )));
        }
        let [c0, c1, c2, c3, records @ ..] = rest else {
            return Err(eof("SurfaceClass section truncated at texture count"));
        };
        let count = u32::from_le_bytes([*c0, *c1, *c2, *c3]) as usize;
        if count > records.len() / TEXTURE_RECORD_BYTES {
            return Err(eof(format!(
                "SurfaceClass texture count {count} exceeds what the remaining {} bytes can hold",
                records.len()
            )));
        }
        let trailing = records.len() - count * TEXTURE_RECORD_BYTES;
        if trailing != 0 {
            return Err(invalid(format!(
                "SurfaceClass section has {trailing} trailing bytes"
            )));
        }
        let textures = records
            .as_chunks::<TEXTURE_RECORD_BYTES>()
            .0
            .iter()
            .enumerate()
            .map(|(index, &[class, rules])| TextureSurface::from_wire(index, class, rules))
            .collect::<crate::Result<_>>()?;
        Ok(Self { textures })
    }

    /// One entry per TextureNames entry.
    pub fn validate_against_level(&self, texture_name_count: usize) -> crate::Result<()> {
        if self.textures.len() != texture_name_count {
            return Err(invalid(format!(
                "SurfaceClass carries {} texture records for {texture_name_count} texture names",
                self.textures.len()
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "surface_class_tests.rs"]
mod tests;
