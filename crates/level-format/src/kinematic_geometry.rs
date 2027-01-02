// KinematicGeometry PRL section (ID 43): origin-relative brush mover geometry,
// each mover with its own resolved path nodes.
// See: context/lib/build_pipeline.md §PRL section IDs (KinematicGeometry, id 43).

use std::collections::HashSet;
use std::ops::Range;

use crate::FormatError;
use crate::geometry::Vertex;
use glam::Vec3;

pub const KINEMATIC_GEOMETRY_VERSION: u16 = 10;
/// Two nodes in a row must stand farther apart than this, and a mover's first
/// node no farther than this from the mover's origin.
pub const KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH: f32 = f32::EPSILON;
const PATH_NODE_MIN_ENCODED_BYTES: usize = 4 + 12;
const VERTEX_ENCODED_BYTES: usize = 36;
const FACE_ENCODED_BYTES: usize = 4 + 4 + 4;
const MOVE_MODE_ONCE: u8 = 0;
const MOVE_MODE_PING_PONG: u8 = 1;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct KinematicGeometrySection {
    pub movers: Vec<KinematicMoverRecord>,
}

/// Whether a mover holds shut what it seals from its level's start until
/// something starts it. One that sets off by itself is open a tick later, and
/// one with a single waypoint has nowhere to open to, so it only turns in place.
///
/// The one rule for a level that no player is in yet: the engine asks it of the
/// next level's doors at a seam, and the compiler warns by it.
pub fn holds_shut_from_start(waypoints: usize, start_on_spawn: bool) -> bool {
    waypoints >= 2 && !start_on_spawn
}

#[derive(Debug, Clone, PartialEq)]
pub struct KinematicMoverRecord {
    pub mover_id: u32,
    pub name: String,
    pub tags: Vec<String>,
    pub origin: [f32; 3],
    /// The path in travel order; node 0 is the mover's origin. A node's index
    /// is the runtime's `segment_index`.
    pub nodes: Vec<KinematicPathNode>,
    pub speed: f32,
    pub wait_ms: f32,
    pub move_mode: u8,
    pub start_on_spawn: bool,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// One entry per face, in the order of the triangle fans in `indices`; see
    /// [`face_index_ranges`]. Nothing checks that the two counts agree. Readers
    /// draw triangles past the last face opaque and stop every query at them,
    /// and skip a face past the last triangle.
    pub face_meta: Vec<KinematicFaceMeta>,
    pub spin_axis: [f32; 3],
    pub spin_speed_deg_s: f32,
    pub spin_accel_deg_s2: f32,
    pub carry_yaw: bool,
    pub block_policy: String,
    pub crush_damage: f32,
    /// FGD `crush_damage_type`: the damage type a crush deals, by name.
    /// Absent: the mod's default type, if any.
    pub crush_damage_type: Option<String>,
    pub crush_interval_ms: f32,
    /// `None` inherits the mod default; `Some(0.0)` explicitly disables it.
    pub auto_close_ms: Option<f32>,
    pub open_event: Option<String>,
    pub close_event: Option<String>,
    pub blocked_event: Option<String>,
    pub crush_event: Option<String>,
    /// Portals fully covered by this mover while docked at waypoint zero.
    /// Presentation-only: camera visibility derives the live blocked set.
    pub sealed_portal_ids: Vec<u32>,
    /// Dynamic AlphaLights records carried by this mover. These are derived
    /// compiler links, not mover geometry.
    pub carried_lights: Vec<MemberLight>,
    /// Presentation-only sound keys for the mover's transition edges; never
    /// part of the multiplayer static-content hash.
    pub open_sound: Option<String>,
    pub close_sound: Option<String>,
    pub blocked_sound: Option<String>,
    pub crush_sound: Option<String>,
}

/// One face of a mover: a side of one of its brushes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KinematicFaceMeta {
    pub leaf_index: u32,
    pub texture_index: u32,
    /// The brush this face is a side of, numbered from 0 within its mover over
    /// the brushes that hold a face, in authored order. A mover's faces come
    /// brush by brush, so an entry repeats the last one's brush or names the
    /// next.
    pub source_brush: u32,
}

/// One dynamic light in the positional AlphaLights namespace carried by a
/// kinematic mover. `local_offset` is derived at compile time from the mover's
/// spawn pose and composed against the runtime interpolated mover pose.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberLight {
    pub alpha_light_index: u32,
    pub local_offset: [f32; 3],
}

/// One stop on a mover's path. The name is unique within its mover's path;
/// `go_to_path_node` finds the stop by it.
#[derive(Debug, Clone, PartialEq)]
pub struct KinematicPathNode {
    pub name: String,
    pub origin: [f32; 3],
}

impl KinematicGeometrySection {
    pub fn byte_len(&self) -> usize {
        2 + 4 + self.movers.iter().map(mover_byte_len).sum::<usize>()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&KINEMATIC_GEOMETRY_VERSION.to_le_bytes());
        write_count(&mut buf, self.movers.len());
        for mover in &self.movers {
            write_mover(&mut buf, mover);
        }
        buf
    }

    pub fn from_bytes(data: &[u8]) -> crate::Result<Self> {
        let mut offset = 0usize;
        let version = read_u16(data, &mut offset, "version")?;
        if version != KINEMATIC_GEOMETRY_VERSION {
            return invalid_data(format!(
                "kinematic geometry: unsupported version {version} (expected {KINEMATIC_GEOMETRY_VERSION}); recompile the .prl with the current `prl-build`"
            ));
        }

        let mover_count = read_count(data, &mut offset, "mover count")?;
        let mut movers = Vec::new();
        for mover_idx in 0..mover_count {
            movers.push(read_mover(data, &mut offset, mover_idx)?);
        }
        validate_unique_mover_ids(&movers)?;

        if offset != data.len() {
            return invalid_data(format!(
                "kinematic geometry: trailing bytes: expected {offset}, got {}",
                data.len()
            ));
        }

        Ok(Self { movers })
    }
}

/// The run of `indices` each of a mover's `faces` draws, in face order. The
/// compiler emits a face as one triangle fan over vertices no other face uses,
/// so a fan ends where the triangles stop sharing its first index. Shorter than
/// `faces` when the indices run out first; indices past the last range belong
/// to no face.
pub fn face_index_ranges<'a>(
    indices: &'a [u32],
    faces: &'a [KinematicFaceMeta],
) -> impl Iterator<Item = (&'a KinematicFaceMeta, Range<usize>)> {
    let mut start = 0usize;
    faces.iter().map_while(move |face| {
        let triangles = indices.get(start..)?.as_chunks::<3>().0;
        let base = triangles.first()?[0];
        let fan = triangles.iter().take_while(|corners| corners[0] == base);
        let range = start..start + fan.count() * 3;
        start = range.end;
        Some((face, range))
    })
}

fn mover_byte_len(mover: &KinematicMoverRecord) -> usize {
    let string_len = |value: &str| 4 + value.len();
    let optional_string_len = |value: Option<&String>| match value {
        Some(value) => 1 + string_len(value),
        None => 1,
    };
    4 + string_len(&mover.name)
        + 4
        + mover.tags.iter().map(|tag| string_len(tag)).sum::<usize>()
        + 12
        + 4
        + mover
            .nodes
            .iter()
            .map(|node| string_len(&node.name) + 12)
            .sum::<usize>()
        + 4
        + 4
        + 1
        + 1
        + 4
        + mover.vertices.len() * VERTEX_ENCODED_BYTES
        + 4
        + mover.indices.len() * 4
        + 4
        + mover.face_meta.len() * FACE_ENCODED_BYTES
        + 12
        + 4
        + 4
        + 1
        + string_len(&mover.block_policy)
        + 4
        + 4
        + 1
        + usize::from(mover.auto_close_ms.is_some()) * 4
        + optional_string_len(mover.open_event.as_ref())
        + optional_string_len(mover.close_event.as_ref())
        + optional_string_len(mover.blocked_event.as_ref())
        + optional_string_len(mover.crush_event.as_ref())
        + 4
        + mover.sealed_portal_ids.len() * 4
        + 4
        + mover.carried_lights.len() * 16
        + optional_string_len(mover.open_sound.as_ref())
        + optional_string_len(mover.close_sound.as_ref())
        + optional_string_len(mover.blocked_sound.as_ref())
        + optional_string_len(mover.crush_sound.as_ref())
        + optional_string_len(mover.crush_damage_type.as_ref())
}

fn validate_unique_mover_ids(movers: &[KinematicMoverRecord]) -> crate::Result<()> {
    let mut mover_ids = HashSet::new();
    for (mover_idx, mover) in movers.iter().enumerate() {
        if !mover_ids.insert(mover.mover_id) {
            return invalid_data(format!(
                "kinematic geometry: duplicate mover_id {} at mover {mover_idx}",
                mover.mover_id
            ));
        }
    }
    Ok(())
}

fn write_mover(buf: &mut Vec<u8>, mover: &KinematicMoverRecord) {
    buf.extend_from_slice(&mover.mover_id.to_le_bytes());
    write_string(buf, &mover.name);
    write_count(buf, mover.tags.len());
    for tag in &mover.tags {
        write_string(buf, tag);
    }
    write_vec3(buf, mover.origin);
    write_count(buf, mover.nodes.len());
    for node in &mover.nodes {
        write_string(buf, &node.name);
        write_vec3(buf, node.origin);
    }
    buf.extend_from_slice(&mover.speed.to_le_bytes());
    buf.extend_from_slice(&mover.wait_ms.to_le_bytes());
    buf.push(mover.move_mode);
    buf.push(if mover.start_on_spawn { 1 } else { 0 });

    write_count(buf, mover.vertices.len());
    for vertex in &mover.vertices {
        write_vertex(buf, vertex);
    }
    write_count(buf, mover.indices.len());
    for &index in &mover.indices {
        buf.extend_from_slice(&index.to_le_bytes());
    }
    write_count(buf, mover.face_meta.len());
    for face in &mover.face_meta {
        buf.extend_from_slice(&face.leaf_index.to_le_bytes());
        buf.extend_from_slice(&face.texture_index.to_le_bytes());
        buf.extend_from_slice(&face.source_brush.to_le_bytes());
    }

    write_vec3(buf, mover.spin_axis);
    buf.extend_from_slice(&mover.spin_speed_deg_s.to_le_bytes());
    buf.extend_from_slice(&mover.spin_accel_deg_s2.to_le_bytes());
    buf.push(if mover.carry_yaw { 1 } else { 0 });
    write_string(buf, &mover.block_policy);
    buf.extend_from_slice(&mover.crush_damage.to_le_bytes());
    buf.extend_from_slice(&mover.crush_interval_ms.to_le_bytes());
    write_optional_f32(buf, mover.auto_close_ms);
    write_optional_string(buf, mover.open_event.as_deref());
    write_optional_string(buf, mover.close_event.as_deref());
    write_optional_string(buf, mover.blocked_event.as_deref());
    write_optional_string(buf, mover.crush_event.as_deref());
    write_count(buf, mover.sealed_portal_ids.len());
    for &portal_id in &mover.sealed_portal_ids {
        buf.extend_from_slice(&portal_id.to_le_bytes());
    }
    write_count(buf, mover.carried_lights.len());
    for member in &mover.carried_lights {
        buf.extend_from_slice(&member.alpha_light_index.to_le_bytes());
        write_vec3(buf, member.local_offset);
    }
    write_optional_string(buf, mover.open_sound.as_deref());
    write_optional_string(buf, mover.close_sound.as_deref());
    write_optional_string(buf, mover.blocked_sound.as_deref());
    write_optional_string(buf, mover.crush_sound.as_deref());
    write_optional_string(buf, mover.crush_damage_type.as_deref());
}

fn read_mover(
    data: &[u8],
    offset: &mut usize,
    mover_idx: usize,
) -> crate::Result<KinematicMoverRecord> {
    let mover_id = read_u32(data, offset, &format!("mover {mover_idx} id"))?;
    let name = read_string(data, offset, &format!("mover {mover_idx} name"))?;
    let tag_count = read_bounded_count(data, offset, &format!("mover {mover_idx} tag count"), 4)?;
    let mut tags = Vec::with_capacity(tag_count);
    for tag_idx in 0..tag_count {
        tags.push(read_string(
            data,
            offset,
            &format!("mover {mover_idx} tag {tag_idx}"),
        )?);
    }
    let origin = read_vec3(data, offset, &format!("mover {mover_idx} origin"))?;
    let nodes = read_path_nodes(data, offset, mover_idx)?;
    let speed = read_f32(data, offset, &format!("mover {mover_idx} speed"))?;
    let wait_ms = read_f32(data, offset, &format!("mover {mover_idx} wait_ms"))?;
    let move_mode = read_u8(data, offset, &format!("mover {mover_idx} move_mode"))?;
    if move_mode != MOVE_MODE_ONCE && move_mode != MOVE_MODE_PING_PONG {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} has invalid move_mode {move_mode}"
        ));
    }
    let start_on_spawn_raw = read_u8(data, offset, &format!("mover {mover_idx} start_on_spawn"))?;
    let start_on_spawn = match start_on_spawn_raw {
        0 => false,
        1 => true,
        value => {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} has invalid start_on_spawn byte {value}"
            ));
        }
    };

    let vertex_count = read_bounded_count(
        data,
        offset,
        &format!("mover {mover_idx} vertex count"),
        VERTEX_ENCODED_BYTES,
    )?;
    let mut vertices = Vec::with_capacity(vertex_count);
    for vertex_idx in 0..vertex_count {
        vertices.push(read_vertex(data, offset, mover_idx, vertex_idx)?);
    }

    let index_count =
        read_bounded_count(data, offset, &format!("mover {mover_idx} index count"), 4)?;
    let mut indices = Vec::with_capacity(index_count);
    for index_idx in 0..index_count {
        indices.push(read_u32(
            data,
            offset,
            &format!("mover {mover_idx} index {index_idx}"),
        )?);
    }

    let face_count = read_bounded_count(
        data,
        offset,
        &format!("mover {mover_idx} face_meta count"),
        FACE_ENCODED_BYTES,
    )?;
    let mut face_meta = Vec::with_capacity(face_count);
    for face_idx in 0..face_count {
        let leaf_index = read_u32(
            data,
            offset,
            &format!("mover {mover_idx} face_meta {face_idx} leaf_index"),
        )?;
        let texture_index = read_u32(
            data,
            offset,
            &format!("mover {mover_idx} face_meta {face_idx} texture_index"),
        )?;
        let source_brush = read_u32(
            data,
            offset,
            &format!("mover {mover_idx} face_meta {face_idx} source_brush"),
        )?;
        face_meta.push(KinematicFaceMeta {
            leaf_index,
            texture_index,
            source_brush,
        });
    }

    let spin_axis = read_vec3(data, offset, &format!("mover {mover_idx} spin_axis"))?;
    let spin_speed_deg_s = read_f32(data, offset, &format!("mover {mover_idx} spin_speed_deg_s"))?;
    let spin_accel_deg_s2 = read_f32(
        data,
        offset,
        &format!("mover {mover_idx} spin_accel_deg_s2"),
    )?;
    let carry_yaw = match read_u8(data, offset, &format!("mover {mover_idx} carry_yaw"))? {
        0 => false,
        1 => true,
        value => {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} has invalid carry_yaw byte {value}"
            ));
        }
    };

    let block_policy = read_string(data, offset, &format!("mover {mover_idx} block_policy"))?;
    let crush_damage = read_f32(data, offset, &format!("mover {mover_idx} crush_damage"))?;
    let crush_interval_ms = read_f32(
        data,
        offset,
        &format!("mover {mover_idx} crush_interval_ms"),
    )?;
    let auto_close_ms =
        read_optional_f32(data, offset, &format!("mover {mover_idx} auto_close_ms"))?;
    let open_event = read_optional_string(data, offset, &format!("mover {mover_idx} open_event"))?;
    let close_event =
        read_optional_string(data, offset, &format!("mover {mover_idx} close_event"))?;
    let blocked_event =
        read_optional_string(data, offset, &format!("mover {mover_idx} blocked_event"))?;
    let crush_event =
        read_optional_string(data, offset, &format!("mover {mover_idx} crush_event"))?;

    let sealed_portal_ids = {
        let count = read_count(
            data,
            offset,
            &format!("mover {mover_idx} sealed_portal_ids count"),
        )?;
        let portal_id_bytes = count.checked_mul(std::mem::size_of::<u32>()).ok_or_else(|| {
            FormatError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "kinematic geometry: mover {mover_idx} sealed_portal_ids count {count} overflows its byte length"
                ),
            ))
        })?;
        let bytes_remaining = data.len().saturating_sub(*offset);
        if portal_id_bytes > bytes_remaining {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} sealed_portal_ids count {count} requires {portal_id_bytes} bytes but only {bytes_remaining} remain"
            ));
        }
        let mut portal_ids = Vec::new();
        portal_ids.try_reserve_exact(count).map_err(|_| {
            FormatError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "kinematic geometry: cannot reserve {count} sealed_portal_ids for mover {mover_idx}"
                ),
            ))
        })?;
        for portal_idx in 0..count {
            portal_ids.push(read_u32(
                data,
                offset,
                &format!("mover {mover_idx} sealed_portal_ids {portal_idx}"),
            )?);
        }
        portal_ids
    };

    let carried_lights = {
        let count = read_count(
            data,
            offset,
            &format!("mover {mover_idx} carried_lights count"),
        )?;
        let member_bytes = count.checked_mul(4 + 12).ok_or_else(|| {
            FormatError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "kinematic geometry: mover {mover_idx} carried_lights count {count} overflows its byte length"
                ),
            ))
        })?;
        let bytes_remaining = data.len().saturating_sub(*offset);
        if member_bytes > bytes_remaining {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} carried_lights count {count} requires {member_bytes} bytes but only {bytes_remaining} remain"
            ));
        }
        let mut members = Vec::new();
        members.try_reserve_exact(count).map_err(|_| {
            FormatError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "kinematic geometry: cannot reserve {count} carried_lights for mover {mover_idx}"
                ),
            ))
        })?;
        for member_idx in 0..count {
            let alpha_light_index = read_u32(
                data,
                offset,
                &format!("mover {mover_idx} carried_lights {member_idx} alpha_light_index"),
            )?;
            let local_offset = read_vec3(
                data,
                offset,
                &format!("mover {mover_idx} carried_lights {member_idx} local_offset"),
            )?;
            if !local_offset.iter().all(|component| component.is_finite()) {
                return invalid_data(format!(
                    "kinematic geometry: mover {mover_idx} carried_lights {member_idx} local_offset is non-finite: {local_offset:?}"
                ));
            }
            members.push(MemberLight {
                alpha_light_index,
                local_offset,
            });
        }
        members
    };

    let open_sound = read_optional_string(data, offset, &format!("mover {mover_idx} open_sound"))?;
    let close_sound =
        read_optional_string(data, offset, &format!("mover {mover_idx} close_sound"))?;
    let blocked_sound =
        read_optional_string(data, offset, &format!("mover {mover_idx} blocked_sound"))?;
    let crush_sound =
        read_optional_string(data, offset, &format!("mover {mover_idx} crush_sound"))?;
    let crush_damage_type = read_optional_string(
        data,
        offset,
        &format!("mover {mover_idx} crush_damage_type"),
    )?;

    let mover = KinematicMoverRecord {
        mover_id,
        name,
        tags,
        origin,
        nodes,
        speed,
        wait_ms,
        move_mode,
        start_on_spawn,
        vertices,
        indices,
        face_meta,
        spin_axis,
        spin_speed_deg_s,
        spin_accel_deg_s2,
        carry_yaw,
        block_policy,
        crush_damage,
        crush_interval_ms,
        auto_close_ms,
        open_event,
        close_event,
        blocked_event,
        crush_event,
        sealed_portal_ids,
        carried_lights,
        open_sound,
        close_sound,
        blocked_sound,
        crush_sound,
        crush_damage_type,
    };
    validate_mover_geometry(mover_idx, &mover)?;
    validate_path_nodes(mover_idx, &mover)?;
    Ok(mover)
}

fn read_path_nodes(
    data: &[u8],
    offset: &mut usize,
    mover_idx: usize,
) -> crate::Result<Vec<KinematicPathNode>> {
    let count = read_bounded_count(
        data,
        offset,
        &format!("mover {mover_idx} path node count"),
        PATH_NODE_MIN_ENCODED_BYTES,
    )?;
    (0..count)
        .map(|node_idx| {
            let ctx = format!("mover {mover_idx} path node {node_idx}");
            Ok(KinematicPathNode {
                name: read_string(data, offset, &format!("{ctx} name"))?,
                origin: read_vec3(data, offset, &format!("{ctx} origin"))?,
            })
        })
        .collect()
}

/// A mover that never spins needs two nodes to travel between. A name repeated
/// in one path would make `go_to_path_node` ambiguous.
fn validate_path_nodes(mover_idx: usize, mover: &KinematicMoverRecord) -> crate::Result<()> {
    let Some(first) = mover.nodes.first() else {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} has no path nodes"
        ));
    };
    if mover.nodes.len() < 2 && mover.spin_speed_deg_s == 0.0 {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} has one path node and no spin; at least 2 required"
        ));
    }
    let mut names = HashSet::new();
    let mut previous: Option<&KinematicPathNode> = None;
    for (node_idx, node) in mover.nodes.iter().enumerate() {
        if node.name.trim().is_empty() {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} path node {node_idx} has a blank name"
            ));
        }
        if !names.insert(node.name.as_str()) {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} repeats path node name `{}`",
                node.name
            ));
        }
        if !node.origin.iter().all(|component| component.is_finite()) {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} path node `{}` origin is non-finite: {:?}",
                node.name, node.origin
            ));
        }
        if let Some(previous) = previous
            && node_distance(previous.origin, node.origin) <= KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH
        {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} path has a zero-length segment ending at node `{}`",
                node.name
            ));
        }
        previous = Some(node);
    }
    if node_distance(mover.origin, first.origin) > KINEMATIC_WAYPOINT_MIN_SEGMENT_LENGTH {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} origin {:?} is not its first path node `{}` at {:?}",
            mover.origin, first.name, first.origin
        ));
    }
    Ok(())
}

fn node_distance(from: [f32; 3], to: [f32; 3]) -> f32 {
    Vec3::from_array(from).distance(Vec3::from_array(to))
}

fn write_vertex(buf: &mut Vec<u8>, vertex: &Vertex) {
    for component in vertex.position {
        buf.extend_from_slice(&component.to_le_bytes());
    }
    for component in vertex.uv {
        buf.extend_from_slice(&component.to_le_bytes());
    }
    for component in vertex.normal_oct {
        buf.extend_from_slice(&component.to_le_bytes());
    }
    for component in vertex.tangent_packed {
        buf.extend_from_slice(&component.to_le_bytes());
    }
    for component in vertex.lightmap_uv {
        buf.extend_from_slice(&component.to_le_bytes());
    }
    buf.extend_from_slice(&vertex.lightmap_block.to_le_bytes());
    buf.extend_from_slice(&0u16.to_le_bytes());
}

fn read_vertex(
    data: &[u8],
    offset: &mut usize,
    mover_idx: usize,
    vertex_idx: usize,
) -> crate::Result<Vertex> {
    let position = read_vec3(
        data,
        offset,
        &format!("mover {mover_idx} vertex {vertex_idx} position"),
    )?;
    let uv = [
        read_f32(
            data,
            offset,
            &format!("mover {mover_idx} vertex {vertex_idx} uv.u"),
        )?,
        read_f32(
            data,
            offset,
            &format!("mover {mover_idx} vertex {vertex_idx} uv.v"),
        )?,
    ];
    let normal_oct = [
        read_u16(
            data,
            offset,
            &format!("mover {mover_idx} vertex {vertex_idx} normal.u"),
        )?,
        read_u16(
            data,
            offset,
            &format!("mover {mover_idx} vertex {vertex_idx} normal.v"),
        )?,
    ];
    let tangent_packed = [
        read_u16(
            data,
            offset,
            &format!("mover {mover_idx} vertex {vertex_idx} tangent.u"),
        )?,
        read_u16(
            data,
            offset,
            &format!("mover {mover_idx} vertex {vertex_idx} tangent.v"),
        )?,
    ];
    let lightmap_uv = [
        read_u16(
            data,
            offset,
            &format!("mover {mover_idx} vertex {vertex_idx} lightmap.u"),
        )?,
        read_u16(
            data,
            offset,
            &format!("mover {mover_idx} vertex {vertex_idx} lightmap.v"),
        )?,
    ];
    let lightmap_block = read_u16(
        data,
        offset,
        &format!("mover {mover_idx} vertex {vertex_idx} lightmap_block"),
    )?;
    let _padding = read_u16(
        data,
        offset,
        &format!("mover {mover_idx} vertex {vertex_idx} padding"),
    )?;
    Ok(Vertex {
        position,
        uv,
        normal_oct,
        tangent_packed,
        lightmap_uv,
        lightmap_block,
        animated_block: 0,
    })
}

fn validate_mover_geometry(mover_idx: usize, mover: &KinematicMoverRecord) -> crate::Result<()> {
    if !mover.origin.iter().all(|component| component.is_finite()) {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} origin is non-finite: {:?}",
            mover.origin
        ));
    }
    if !mover.speed.is_finite() || mover.speed <= 0.0 {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} speed must be finite and positive, got {}",
            mover.speed
        ));
    }
    if !mover.wait_ms.is_finite() || mover.wait_ms < 0.0 {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} wait_ms must be finite and non-negative, got {}",
            mover.wait_ms
        ));
    }
    if !matches!(
        mover.block_policy.as_str(),
        "displace" | "reverse" | "stop" | "crush"
    ) {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} has invalid block_policy `{}`",
            mover.block_policy
        ));
    }
    for (field, value) in [
        ("crush_damage", Some(mover.crush_damage)),
        ("crush_interval_ms", Some(mover.crush_interval_ms)),
        ("auto_close_ms", mover.auto_close_ms),
    ] {
        let Some(value) = value else {
            continue;
        };
        if !value.is_finite() || value < 0.0 {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} {field} must be finite and non-negative, got {value}"
            ));
        }
    }
    if !mover
        .spin_axis
        .iter()
        .all(|component| component.is_finite())
    {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} spin_axis is non-finite: {:?}",
            mover.spin_axis
        ));
    }
    if !mover.spin_speed_deg_s.is_finite() {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} spin_speed_deg_s must be finite, got {}",
            mover.spin_speed_deg_s
        ));
    }
    if mover.spin_speed_deg_s != 0.0
        && Vec3::from_array(mover.spin_axis).normalize_or_zero() == Vec3::ZERO
    {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} has nonzero spin_speed_deg_s but spin_axis normalizes to zero"
        ));
    }
    if !mover.spin_accel_deg_s2.is_finite() || mover.spin_accel_deg_s2 < 0.0 {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} spin_accel_deg_s2 must be finite and non-negative, got {}",
            mover.spin_accel_deg_s2
        ));
    }
    if !mover.indices.len().is_multiple_of(3) {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} index count {} is not divisible by 3",
            mover.indices.len()
        ));
    }
    if mover.vertices.is_empty() || mover.indices.is_empty() {
        return invalid_data(format!(
            "kinematic geometry: mover {mover_idx} geometry must contain vertices and indices"
        ));
    }
    for (vertex_idx, vertex) in mover.vertices.iter().enumerate() {
        if !vertex
            .position
            .iter()
            .all(|component| component.is_finite())
        {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} vertex {vertex_idx} has non-finite position {:?}",
                vertex.position
            ));
        }
        if !vertex.uv.iter().all(|component| component.is_finite()) {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} vertex {vertex_idx} has non-finite UV {:?}",
                vertex.uv
            ));
        }
        if vertex.lightmap_uv != [0, 0] || vertex.lightmap_block != 0 {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} vertex {vertex_idx} carries lightmap data"
            ));
        }
    }
    for (index_idx, &vertex_index) in mover.indices.iter().enumerate() {
        if vertex_index as usize >= mover.vertices.len() {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} index {index_idx} references vertex {vertex_index} out of range for {} vertices",
                mover.vertices.len()
            ));
        }
    }
    validate_source_brushes(mover_idx, &mover.face_meta)
}

/// Whoever groups faces by brush reads each run of one number as a whole brush,
/// so a sequence that skips a brush or comes back to one is refused.
fn validate_source_brushes(mover_idx: usize, faces: &[KinematicFaceMeta]) -> crate::Result<()> {
    let mut last = None;
    for (face_idx, face) in faces.iter().enumerate() {
        let brush = face.source_brush;
        let follows = match last {
            None => brush == 0,
            Some(last) => brush == last || brush.checked_sub(1) == Some(last),
        };
        if !follows {
            return invalid_data(format!(
                "kinematic geometry: mover {mover_idx} face_meta {face_idx} source_brush {brush} must be {}; recompile the .prl with the current `prl-build`",
                last.map_or("0".to_string(), |last| format!("{last} or one more"))
            ));
        }
        last = Some(brush);
    }
    Ok(())
}

fn write_count(buf: &mut Vec<u8>, count: usize) {
    buf.extend_from_slice(&(count as u32).to_le_bytes());
}

fn write_vec3(buf: &mut Vec<u8>, values: [f32; 3]) {
    for component in values {
        buf.extend_from_slice(&component.to_le_bytes());
    }
}

fn write_string(buf: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    buf.extend_from_slice(bytes);
}

fn write_optional_string(buf: &mut Vec<u8>, value: Option<&str>) {
    match value {
        Some(value) => {
            buf.push(1);
            write_string(buf, value);
        }
        None => buf.push(0),
    }
}

fn write_optional_f32(buf: &mut Vec<u8>, value: Option<f32>) {
    match value {
        Some(value) => {
            buf.push(1);
            buf.extend_from_slice(&value.to_le_bytes());
        }
        None => buf.push(0),
    }
}

fn read_count(data: &[u8], offset: &mut usize, ctx: &str) -> crate::Result<usize> {
    Ok(read_u32(data, offset, ctx)? as usize)
}

/// A list's length, refused when the bytes left cannot hold that many entries:
/// a corrupt count must not size an allocation.
fn read_bounded_count(
    data: &[u8],
    offset: &mut usize,
    ctx: &str,
    min_entry_bytes: usize,
) -> crate::Result<usize> {
    let count = read_count(data, offset, ctx)?;
    let bytes_remaining = data.len().saturating_sub(*offset);
    if count > bytes_remaining / min_entry_bytes {
        return invalid_data(format!(
            "kinematic geometry: {ctx} {count} exceeds the {bytes_remaining} bytes remaining"
        ));
    }
    Ok(count)
}

fn read_u8(data: &[u8], offset: &mut usize, ctx: &str) -> crate::Result<u8> {
    if *offset + 1 > data.len() {
        return unexpected_eof(format!("kinematic geometry: truncated {ctx}"));
    }
    let value = data[*offset];
    *offset += 1;
    Ok(value)
}

fn read_optional_string(
    data: &[u8],
    offset: &mut usize,
    ctx: &str,
) -> crate::Result<Option<String>> {
    match read_u8(data, offset, &format!("{ctx} presence"))? {
        0 => Ok(None),
        1 => read_string(data, offset, ctx).map(Some),
        value => invalid_data(format!(
            "kinematic geometry: {ctx} has invalid presence byte {value}"
        )),
    }
}

fn read_optional_f32(data: &[u8], offset: &mut usize, ctx: &str) -> crate::Result<Option<f32>> {
    match read_u8(data, offset, &format!("{ctx} presence"))? {
        0 => Ok(None),
        1 => read_f32(data, offset, ctx).map(Some),
        value => invalid_data(format!(
            "kinematic geometry: {ctx} has invalid presence byte {value}"
        )),
    }
}

fn read_u16(data: &[u8], offset: &mut usize, ctx: &str) -> crate::Result<u16> {
    if *offset + 2 > data.len() {
        return unexpected_eof(format!("kinematic geometry: truncated {ctx}"));
    }
    let value = u16::from_le_bytes([data[*offset], data[*offset + 1]]);
    *offset += 2;
    Ok(value)
}

fn read_u32(data: &[u8], offset: &mut usize, ctx: &str) -> crate::Result<u32> {
    if *offset + 4 > data.len() {
        return unexpected_eof(format!("kinematic geometry: truncated {ctx}"));
    }
    let value = u32::from_le_bytes([
        data[*offset],
        data[*offset + 1],
        data[*offset + 2],
        data[*offset + 3],
    ]);
    *offset += 4;
    Ok(value)
}

fn read_f32(data: &[u8], offset: &mut usize, ctx: &str) -> crate::Result<f32> {
    if *offset + 4 > data.len() {
        return unexpected_eof(format!("kinematic geometry: truncated {ctx}"));
    }
    let value = f32::from_le_bytes([
        data[*offset],
        data[*offset + 1],
        data[*offset + 2],
        data[*offset + 3],
    ]);
    *offset += 4;
    Ok(value)
}

fn read_vec3(data: &[u8], offset: &mut usize, ctx: &str) -> crate::Result<[f32; 3]> {
    Ok([
        read_f32(data, offset, ctx)?,
        read_f32(data, offset, ctx)?,
        read_f32(data, offset, ctx)?,
    ])
}

fn read_string(data: &[u8], offset: &mut usize, ctx: &str) -> crate::Result<String> {
    let byte_len = read_count(data, offset, &format!("{ctx} length"))?;
    if *offset + byte_len > data.len() {
        return unexpected_eof(format!("kinematic geometry: truncated {ctx} payload"));
    }
    let string = std::str::from_utf8(&data[*offset..*offset + byte_len]).map_err(|_| {
        FormatError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("kinematic geometry: invalid UTF-8 in {ctx}"),
        ))
    })?;
    *offset += byte_len;
    Ok(string.to_string())
}

fn unexpected_eof<T>(message: String) -> crate::Result<T> {
    Err(FormatError::Io(std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        message,
    )))
}

fn invalid_data<T>(message: String) -> crate::Result<T> {
    Err(FormatError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message,
    )))
}

#[cfg(test)]
mod tests;
