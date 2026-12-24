// Assemblies PRL section (ID 67): the map's groups, and the group around each
// entity a level script can ask for.
// See: context/lib/build_pipeline.md §PRL section IDs (Assemblies, id 67)

use crate::FormatError;

pub const ASSEMBLIES_VERSION: u16 = 1;
const NO_PARENT: u32 = u32::MAX;
const GROUP_MIN_ENCODED_BYTES: usize = 4 + 4;
const MEMBER_ENCODED_BYTES: usize = 1 + 4 + 4;

/// The record table a member's position counts in. A script reaches entities
/// from these tables and no others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum AssemblyTable {
    /// AlphaLights, id 18.
    Lights = 0,
    /// MapEntity, id 29.
    MapEntities = 1,
    /// FogVolumes, id 30.
    FogVolumes = 2,
    /// KinematicGeometry movers, id 43.
    Movers = 3,
    /// TriggerVolumes, id 44.
    Triggers = 4,
    /// Emissive volumes, id 60.
    EmissiveVolumes = 5,
}

impl AssemblyTable {
    pub const COUNT: usize = 6;
    /// In discriminant order, the order members are listed in.
    pub const ALL: [Self; Self::COUNT] = [
        Self::Lights,
        Self::MapEntities,
        Self::FogVolumes,
        Self::Movers,
        Self::Triggers,
        Self::EmissiveVolumes,
    ];
}

/// One map group.
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssemblyRecord {
    /// The author's name for the group; empty when it has none.
    pub name: String,
    /// The group around this one, always at a lower index.
    pub parent: Option<u32>,
}

/// One entity and the innermost group that holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssemblyMember {
    pub table: AssemblyTable,
    /// The record's position in its table.
    pub position: u32,
    /// An index into [`AssembliesSection::assemblies`].
    pub assembly: u32,
}

/// Written only when some recorded entity is in a group, so a decoded section
/// always holds a group.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssembliesSection {
    /// In map order, but a parent comes before its children.
    pub assemblies: Vec<AssemblyRecord>,
    /// Ordered by table, then position, each entity at most once.
    pub members: Vec<AssemblyMember>,
}

impl AssembliesSection {
    /// The innermost group that holds an entity; `None` for an ungrouped one.
    pub fn group_of(&self, table: AssemblyTable, position: usize) -> Option<u32> {
        let position = u32::try_from(position).ok()?;
        self.members
            .binary_search_by_key(&(table, position), |member| (member.table, member.position))
            .ok()
            .map(|index| self.members[index].assembly)
    }

    pub fn byte_len(&self) -> usize {
        let groups: usize = self
            .assemblies
            .iter()
            .map(|group| GROUP_MIN_ENCODED_BYTES + group.name.len())
            .sum();
        2 + 4 + groups + 4 + self.members.len() * MEMBER_ENCODED_BYTES
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.byte_len());
        out.extend_from_slice(&ASSEMBLIES_VERSION.to_le_bytes());
        out.extend_from_slice(&(self.assemblies.len() as u32).to_le_bytes());
        for group in &self.assemblies {
            out.extend_from_slice(&(group.name.len() as u32).to_le_bytes());
            out.extend_from_slice(group.name.as_bytes());
            out.extend_from_slice(&group.parent.unwrap_or(NO_PARENT).to_le_bytes());
        }
        out.extend_from_slice(&(self.members.len() as u32).to_le_bytes());
        for member in &self.members {
            out.push(member.table as u8);
            out.extend_from_slice(&member.position.to_le_bytes());
            out.extend_from_slice(&member.assembly.to_le_bytes());
        }
        out
    }

    pub fn from_bytes(data: &[u8]) -> crate::Result<Self> {
        let mut reader = Reader { data, offset: 0 };
        let version = u16::from_le_bytes(reader.array("version")?);
        if version != ASSEMBLIES_VERSION {
            return invalid(format!(
                "unsupported version {version} (expected {ASSEMBLIES_VERSION})"
            ));
        }

        let count = reader.count("assembly", GROUP_MIN_ENCODED_BYTES)?;
        if count == 0 {
            return invalid("the assembly tree is empty".to_owned());
        }
        let mut assemblies = Vec::with_capacity(count);
        for index in 0..count {
            let name = reader.string("assembly name")?;
            let parent = match reader.u32("assembly parent")? {
                NO_PARENT => None,
                parent if (parent as usize) < index => Some(parent),
                parent => {
                    return invalid(format!(
                        "assembly {index} states parent {parent}, which does not come before it"
                    ));
                }
            };
            assemblies.push(AssemblyRecord { name, parent });
        }

        let count = reader.count("member", MEMBER_ENCODED_BYTES)?;
        let mut members: Vec<AssemblyMember> = Vec::with_capacity(count);
        for index in 0..count {
            let [table] = reader.array("member table")?;
            let Some(table) = AssemblyTable::ALL.get(usize::from(table)).copied() else {
                return invalid(format!("member {index} has unknown table {table}"));
            };
            let member = AssemblyMember {
                table,
                position: reader.u32("member position")?,
                assembly: reader.u32("member assembly")?,
            };
            if member.assembly as usize >= assemblies.len() {
                return invalid(format!(
                    "member {index} states assembly {}, past the tree's {}",
                    member.assembly,
                    assemblies.len()
                ));
            }
            if let Some(previous) = members.last()
                && (previous.table, previous.position) >= (member.table, member.position)
            {
                return invalid(format!(
                    "member {index} is out of order or repeats the one before it"
                ));
            }
            members.push(member);
        }
        if reader.offset != data.len() {
            return invalid(format!(
                "trailing bytes: expected {}, got {}",
                reader.offset,
                data.len()
            ));
        }
        Ok(Self {
            assemblies,
            members,
        })
    }
}

struct Reader<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize, what: &str) -> crate::Result<&'a [u8]> {
        let taken = self
            .offset
            .checked_add(len)
            .and_then(|end| self.data.get(self.offset..end));
        match taken {
            Some(taken) => {
                self.offset += len;
                Ok(taken)
            }
            None => error(
                std::io::ErrorKind::UnexpectedEof,
                format!("truncated {what}"),
            ),
        }
    }

    fn array<const N: usize>(&mut self, what: &str) -> crate::Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N, what)?);
        Ok(out)
    }

    fn u32(&mut self, what: &str) -> crate::Result<u32> {
        Ok(u32::from_le_bytes(self.array(what)?))
    }

    /// A list's length, refused when the bytes left cannot hold that many
    /// entries: a corrupt count must not size an allocation.
    fn count(&mut self, what: &str, min_entry_bytes: usize) -> crate::Result<usize> {
        let count = self.u32(&format!("{what} count"))? as usize;
        if count > (self.data.len() - self.offset) / min_entry_bytes {
            return invalid(format!("{what} count {count} exceeds the section"));
        }
        Ok(count)
    }

    fn string(&mut self, what: &str) -> crate::Result<String> {
        let len = self.u32(what)? as usize;
        match std::str::from_utf8(self.take(len, what)?) {
            Ok(text) => Ok(text.to_owned()),
            Err(_) => invalid(format!("invalid UTF-8 in {what}")),
        }
    }
}

fn invalid<T>(message: String) -> crate::Result<T> {
    error(std::io::ErrorKind::InvalidData, message)
}

fn error<T>(kind: std::io::ErrorKind, message: String) -> crate::Result<T> {
    Err(FormatError::Io(std::io::Error::new(
        kind,
        format!("assemblies: {message}"),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(table: AssemblyTable, position: u32, assembly: u32) -> AssemblyMember {
        AssemblyMember {
            table,
            position,
            assembly,
        }
    }

    fn sample() -> AssembliesSection {
        AssembliesSection {
            assemblies: vec![
                AssemblyRecord {
                    name: "dart_trap".to_owned(),
                    parent: None,
                },
                AssemblyRecord {
                    name: String::new(),
                    parent: Some(0),
                },
            ],
            members: vec![
                member(AssemblyTable::Lights, 3, 0),
                member(AssemblyTable::MapEntities, 0, 1),
                member(AssemblyTable::MapEntities, 2, 0),
                member(AssemblyTable::EmissiveVolumes, 0, 1),
            ],
        }
    }

    #[test]
    fn a_tree_and_its_members_round_trip() {
        let bytes = sample().to_bytes();
        assert_eq!(sample().byte_len(), bytes.len());
        let section = AssembliesSection::from_bytes(&bytes).unwrap();
        assert_eq!(section, sample());
        assert_eq!(section.group_of(AssemblyTable::MapEntities, 2), Some(0));
        assert_eq!(section.group_of(AssemblyTable::MapEntities, 1), None);
        assert_eq!(section.group_of(AssemblyTable::Movers, 0), None);
        for len in 0..bytes.len() {
            assert!(
                AssembliesSection::from_bytes(&bytes[..len]).is_err(),
                "cut to {len} bytes"
            );
        }
    }

    #[test]
    fn a_malformed_section_is_refused_with_its_reason() {
        let refused = |edit: fn(&mut AssembliesSection), reason: &str| {
            let mut section = sample();
            edit(&mut section);
            let error = AssembliesSection::from_bytes(&section.to_bytes())
                .unwrap_err()
                .to_string();
            assert!(error.contains(reason), "expected `{reason}` in: {error}");
        };
        refused(|s| s.assemblies[0].parent = Some(0), "come before it");
        refused(|s| s.assemblies[0].parent = Some(1), "come before it");
        refused(|s| s.members[3].assembly = 2, "past the tree");
        refused(|s| s.members.swap(1, 2), "out of order or repeats");
        refused(|s| s.members[2].position = 0, "out of order or repeats");
        refused(|s| *s = AssembliesSection::default(), "tree is empty");

        let with = |at: usize, value: u8| {
            let mut bytes = sample().to_bytes();
            bytes[at] = value;
            AssembliesSection::from_bytes(&bytes)
                .unwrap_err()
                .to_string()
        };
        assert!(with(0, 2).contains("unsupported version 2"));
        let first_member = sample().byte_len() - 4 * MEMBER_ENCODED_BYTES;
        assert!(with(first_member, 6).contains("unknown table 6"));
        // The high byte of the group count.
        assert!(with(5, 0xff).contains("exceeds the section"));

        let mut trailing = sample().to_bytes();
        trailing.push(0);
        let error = AssembliesSection::from_bytes(&trailing).unwrap_err();
        assert!(error.to_string().contains("trailing bytes"));
    }
}
