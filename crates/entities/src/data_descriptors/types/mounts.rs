// Character-owned weapon mounts on the mesh descriptor, and the mesh key
// vocabulary both descriptor readers enforce.
// See: context/lib/entity_model.md §2 (MeshComponent, Weapon vocabulary)

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::data_descriptors::{DescriptorError, is_portable_content_relative_asset_path};

use super::entity::MeshDescriptor;

/// Every key `components.mesh` accepts. Both readers reject any other key, so
/// a misspelled field (`weaponMount`) fails load instead of silently opting
/// out. Keep in step with the `MeshDescriptor` SDK type.
pub const MESH_DESCRIPTOR_KEYS: &[&str] = &[
    "model",
    "attachments",
    "shadowBiasScale",
    "shadowOnly",
    "animations",
    "defaultState",
    "locomotion",
    "mounts",
];

/// Every key one `components.mesh.mounts` entry accepts.
pub const MOUNT_KEYS: &[&str] = &["item", "attachments", "holstered", "muzzleSocket"];

/// One character-owned item mount. `attachments` draws in hand (or while gear
/// is worn), `holstered` draws a slung weapon, and `muzzle_socket` describes a
/// built-in weapon. Either or both prop maps may be present; neither may appear
/// beside `muzzle_socket`.
#[derive(Debug, Clone, PartialEq)]
pub struct MountDescriptor {
    /// Canonical weapon name or gear identity, lowered by the SDK. Mod-wide
    /// validation resolves the role; an unresolved item is a load warning.
    pub item: String,
    /// Holder socket → content-relative prop model path, the same shape as
    /// [`MeshDescriptor::attachments`]. `None` for a `muzzleSocket` entry;
    /// present, it is never empty.
    pub attachments: Option<HashMap<String, String>>,
    /// Socket → model path while a carried weapon is holstered. Present maps
    /// are nonempty; a gear role ignores this beside attachments with a warning.
    pub holstered: Option<HashMap<String, String>>,
    /// A socket on the character's own body model that this item's shots leave
    /// from, for a weapon built into the body. The entry mounts nothing; neither
    /// prop map may be present. The socket name is nonempty.
    pub muzzle_socket: Option<String>,
}

impl MeshDescriptor {
    /// Built-in weapons fire from the rig itself and never occupy its hand.
    pub fn is_builtin_weapon(&self, item: &str) -> bool {
        self.mount(item)
            .is_some_and(|entry| entry.muzzle_socket.is_some() && entry.attachments.is_none())
    }

    /// The table entry for `item` (a canonical weapon name), if this
    /// character declares one.
    pub fn mount(&self, item: &str) -> Option<&MountDescriptor> {
        self.mounts
            .as_deref()?
            .iter()
            .find(|entry| entry.item == item)
    }

    /// Every prop model the weapon-mount table lists, across all entries, for
    /// preload sweeps. A model named by several entries repeats.
    pub fn mount_models(&self) -> impl Iterator<Item = &str> {
        self.mounts
            .iter()
            .flatten()
            .flat_map(|entry| [entry.attachments.as_ref(), entry.holstered.as_ref()])
            .flatten()
            .flat_map(|attachments| attachments.values().map(String::as_str))
    }
}

/// How load errors name the character that owns a mesh: its canonical name,
/// or a stand-in for a descriptor that has none.
pub fn mesh_owner_label(canonical_name: Option<&str>) -> String {
    match canonical_name {
        Some(name) => format!("entity `{name}`"),
        None => "an entity without a canonicalName".to_string(),
    }
}

/// Reject a `components.mesh` key outside [`MESH_DESCRIPTOR_KEYS`], naming the
/// key and the character.
pub fn check_mesh_key(owner: &str, key: &str) -> Result<(), DescriptorError> {
    if MESH_DESCRIPTOR_KEYS.contains(&key) {
        return Ok(());
    }
    Err(DescriptorError::InvalidShape {
        reason: format!(
            "{owner}: `components.mesh.{key}` is not a mesh field; expected one of {}",
            MESH_DESCRIPTOR_KEYS.join(", ")
        ),
    })
}

/// Reject a weapon-mount entry key outside [`MOUNT_KEYS`], naming the
/// key and the character.
pub fn check_mount_key(owner: &str, index: usize, key: &str) -> Result<(), DescriptorError> {
    if MOUNT_KEYS.contains(&key) {
        return Ok(());
    }
    Err(DescriptorError::InvalidShape {
        reason: format!(
            "{owner}: `components.mesh.mounts[{index}].{key}` is not a weapon-mount field; expected `item`, `attachments`, `holstered` or `muzzleSocket`"
        ),
    })
}

/// A shape error inside `components.mesh.mounts`, naming the character.
pub fn mount_shape_error(owner: &str, detail: impl std::fmt::Display) -> DescriptorError {
    DescriptorError::InvalidShape {
        reason: format!("{owner}: {detail}"),
    }
}

/// Shared local load rules: unique nonempty identities; at least one prop map
/// or a muzzle socket, with muzzle and prop maps mutually exclusive; nonempty
/// supplied maps/socket names and portable content-relative model paths.
pub fn validate_mounts(owner: &str, entries: &[MountDescriptor]) -> Result<(), DescriptorError> {
    let mut seen = HashSet::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let path = format!("components.mesh.mounts[{index}]");
        if entry.item.is_empty() {
            return Err(mount_shape_error(
                owner,
                format_args!("`{path}.item` must be a non-empty weapon or gear name"),
            ));
        }
        if !seen.insert(entry.item.as_str()) {
            return Err(mount_shape_error(
                owner,
                format_args!(
                    "`{path}.item` repeats item `{}`; each item takes one entry",
                    entry.item
                ),
            ));
        }
        if entry.muzzle_socket.is_some()
            && (entry.attachments.is_some() || entry.holstered.is_some())
        {
            return Err(mount_shape_error(
                owner,
                format_args!(
                    "`{path}` names `muzzleSocket` beside `attachments` or `holstered`; a built-in weapon cannot mount props"
                ),
            ));
        }
        if let Some(socket) = &entry.muzzle_socket {
            if socket.is_empty() {
                return Err(mount_shape_error(
                    owner,
                    format_args!("`{path}.muzzleSocket` must be a non-empty socket name"),
                ));
            }
            continue;
        }
        if entry.attachments.is_none() && entry.holstered.is_none() {
            return Err(mount_shape_error(
                owner,
                format_args!("`{path}` must name `attachments`, `holstered` or `muzzleSocket`"),
            ));
        }
        for (field, attachments) in [
            ("attachments", entry.attachments.as_ref()),
            ("holstered", entry.holstered.as_ref()),
        ] {
            let Some(attachments) = attachments else {
                continue;
            };
            if attachments.is_empty() {
                return Err(mount_shape_error(
                    owner,
                    format_args!(
                        "`{path}.{field}` for item `{}` is empty; an entry mounts at least one socket",
                        entry.item
                    ),
                ));
            }
            // Sort so both runtimes diagnose the same invalid socket first.
            let mut sockets: Vec<_> = attachments.iter().collect();
            sockets.sort();
            for (socket, model) in sockets {
                if socket.is_empty() {
                    return Err(mount_shape_error(
                        owner,
                        format_args!("`{path}.{field}` must not contain an empty socket name"),
                    ));
                }
                if !is_portable_content_relative_asset_path(model) {
                    return Err(mount_shape_error(
                        owner,
                        format_args!(
                            "`{path}.{field}.{socket}` must be a non-empty, content-relative model path using forward slashes with no parent traversal"
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The shared-socket rule for an NPC without equipment: two weapons its
/// attacks name may put the same model on a socket but never different
/// models. Entries for weapons no attack names are ignored. The one-wieldable
/// rule runs first and leaves at most one attack weapon with attachments (a
/// built-in has none), so this check cannot reject today.
pub fn validate_shared_attack_sockets(
    owner: &str,
    mesh: &MeshDescriptor,
    attack_weapons: &[&str],
) -> Result<(), DescriptorError> {
    // socket -> (weapon, model) of the first entry that claimed it.
    let mut claimed: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
    for weapon in attack_weapons {
        let Some(attachments) = mesh
            .mount(weapon)
            .and_then(|entry| entry.attachments.as_ref())
        else {
            continue;
        };
        let mut sockets: Vec<_> = attachments.iter().collect();
        sockets.sort();
        for (socket, model) in sockets {
            match claimed.get(socket.as_str()) {
                Some((first, first_model)) if first_model != model => {
                    return Err(mount_shape_error(
                        owner,
                        format_args!(
                            "attack weapons `{first}` and `{weapon}` mount different models on socket `{socket}` (`{first_model}`, `{model}`); weapons an NPC's attacks name share a socket only with one model"
                        ),
                    ));
                }
                Some(_) => {}
                None => {
                    claimed.insert(socket.as_str(), (weapon, model.as_str()));
                }
            }
        }
    }
    Ok(())
}
