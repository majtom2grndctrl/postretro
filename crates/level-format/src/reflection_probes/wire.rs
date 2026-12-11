// ReflectionProbes (id 54) encode and untrusted decode.
// See: context/lib/build_pipeline.md §PRL section IDs

use super::{
    BindingList, REFLECTION_PROBE_HEADER_BYTES, REFLECTION_PROBE_LIGHTS_PER_PROBE,
    REFLECTION_PROBE_LOBE_COUNT, REFLECTION_PROBE_TILE_BORDER, REFLECTION_PROBES_VERSION,
    ReflectionProbeClass, ReflectionProbeClassTiles, ReflectionProbeFluidBinding,
    ReflectionProbeLightShare, ReflectionProbeRecord, ReflectionProbeRelation,
    ReflectionProbeWorldBinding, ReflectionProbesError, ReflectionProbesSection,
    reflection_probe_colour_chain_bytes, reflection_probe_colour_mips_valid,
    reflection_probe_distance_tile_bytes, reflection_probe_tile_bytes,
};

type Result<T> = std::result::Result<T, ReflectionProbesError>;

/// Largest tile edge a decoder accepts; past it a corrupt header would ask
/// for an absurd texture before the payload length check could catch it.
const MAX_TILE_DIMENSION: u32 = 1024;

const HEADER_SIZE: usize = REFLECTION_PROBE_HEADER_BYTES;
const SHARE_ENTRY_SIZE: usize = 4 + 12 + REFLECTION_PROBE_LOBE_COUNT * 12;
const PROBE_SIZE: usize = 4 + 12 * 3 + 4 + 4 + REFLECTION_PROBE_LIGHTS_PER_PROBE * SHARE_ENTRY_SIZE;
const FLUID_BINDING_SIZE: usize = 12;
const WORLD_BINDING_SIZE: usize = 8;

impl ReflectionProbesSection {
    pub fn byte_len(&self) -> usize {
        HEADER_SIZE
            + self.probes.len() * PROBE_SIZE
            + self.fluid_bindings.len() * FLUID_BINDING_SIZE
            + self.world_bindings.len() * WORLD_BINDING_SIZE
            + (self.probes.len() + 1) * 4
            + self.relation.cells.len() * 4
            + [&self.water, &self.world]
                .iter()
                .map(|class| class.colour.len() + class.distances.len())
                .sum::<usize>()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.byte_len());
        out.extend_from_slice(&REFLECTION_PROBES_VERSION.to_le_bytes());
        u32_out(&mut out, self.water.tile_dimension);
        u32_out(&mut out, self.tile_border);
        u32_out(&mut out, self.atlas_format);
        u32_out(&mut out, self.water.colour_mip_count);
        u32_out(&mut out, self.distance_format);
        count(&mut out, REFLECTION_PROBE_LIGHTS_PER_PROBE);
        count(&mut out, REFLECTION_PROBE_LOBE_COUNT);
        count(&mut out, self.probes.len());
        count(&mut out, self.fluid_bindings.len());
        count(&mut out, self.world_bindings.len());
        u32_out(&mut out, self.world.tile_dimension);
        u32_out(&mut out, self.world.colour_mip_count);
        u32_out(&mut out, self.water_pool_bound);
        u32_out(&mut out, self.world_pool_bound);
        out.extend_from_slice(&self.reflection_distance.to_le_bytes());
        count(&mut out, self.relation.cells.len());
        for probe in &self.probes {
            u32_out(&mut out, probe.source_entity);
            vec3(&mut out, probe.box_min);
            vec3(&mut out, probe.box_max);
            vec3(&mut out, probe.capture_point);
            u32_out(&mut out, probe.water_tile);
            u32_out(&mut out, probe.world_tile);
            for light in &probe.lights {
                u32_out(&mut out, light.roster_index);
                vec3(&mut out, light.reference);
                for lobe in light.shares {
                    vec3(&mut out, lobe);
                }
            }
        }
        for binding in &self.fluid_bindings {
            u32_out(&mut out, binding.volume);
            u32_out(&mut out, binding.face);
            u32_out(&mut out, binding.probe);
        }
        for binding in &self.world_bindings {
            u32_out(&mut out, binding.face);
            u32_out(&mut out, binding.probe);
        }
        // An empty relation is an offset table of zeros.
        if self.relation.offsets.is_empty() {
            for _ in 0..=self.probes.len() {
                u32_out(&mut out, 0);
            }
        } else {
            for &offset in &self.relation.offsets {
                u32_out(&mut out, offset);
            }
        }
        for &cell in &self.relation.cells {
            u32_out(&mut out, cell);
        }
        for class in [&self.water, &self.world] {
            out.extend_from_slice(&class.colour);
            out.extend_from_slice(&class.distances);
        }
        out
    }

    /// Decode untrusted section bytes. Refused, each with a named
    /// [`ReflectionProbesError`]:
    /// - another version (`VersionMismatch`): versions 2 and 3 name a
    ///   re-bake, a later one an engine older than the file;
    /// - a header off the engine's contract: a border other than 1, an
    ///   unknown atlas or distance format, another K or lobe count, a
    ///   non-finite or negative reflection distance;
    /// - a class whose tile dimension is not a multiple of 4 in
    ///   4..=`MAX_TILE_DIMENSION`, or whose colour mip count is 0 or stops
    ///   being whole 4×4 blocks (`ColourMipCount`); a class holding no tile
    ///   may instead write 0 and 0;
    /// - a probe count of 0 (any other count decodes: a level may hold more
    ///   probes of a class than its pool's slot ceiling, which streaming
    ///   serves);
    /// - a probe whose tile index is past its class's tile count
    ///   (`TileIndexPastRegion`) or reused (`TileIndexReused`), or a pool
    ///   bound past its class's tile count;
    /// - a probe whose box min exceeds its max or whose capture point lies
    ///   outside it; a non-finite box, capture point, reference or share, a
    ///   negative reference, or a share outside 0..=1;
    /// - an unused share entry carrying values, or two used entries in one
    ///   probe naming the same roster index (the light's change would count
    ///   twice in the ratio);
    /// - a binding past the probe count (`BindingProbePastCount`), a list out
    ///   of order (`FluidBindingOrder`, `WorldBindingOrder`), or a face bound
    ///   twice (`FluidFaceBoundTwice`, `WorldFaceBoundTwice`);
    /// - a probe holding a water tile without binding a fluid face, binding
    ///   one without a water tile, or the same for world tiles and faces;
    /// - a relation offset table not starting at 0, falling, or not ending at
    ///   the entry count (`RelationOffsets`), or a probe's cells not strictly
    ///   ascending (`RelationCellOrder`);
    /// - an empty relation beside a non-zero pool bound
    ///   (`EmptyRelationWithBound`): only both together mean a level without
    ///   a usable id 51, which the loader keeps all-resident;
    /// - a colour or distance region of the wrong length, or trailing bytes;
    /// - a negative or non-finite distance texel. −0.0 is refused too, by
    ///   choice: the compiler never writes it, and refusing it keeps one bit
    ///   pattern for "no surface".
    ///
    /// Every count is bounded by the bytes left before anything is allocated.
    pub fn from_bytes(data: &[u8]) -> Result<Self> {
        let mut r = Reader { data, offset: 0 };
        let head = decode_head(&mut r)?;
        let water = head.water.read_region(
            &mut r,
            head.water_count,
            head.atlas_format,
            head.distance_format,
        )?;
        let world = head.world.read_region(
            &mut r,
            head.world_count,
            head.atlas_format,
            head.distance_format,
        )?;
        if r.offset != data.len() {
            return invalid(format!(
                "trailing bytes: expected {}, got {}",
                r.offset,
                data.len()
            ));
        }
        Ok(head.into_section(water, world))
    }
}

/// The fixed-size parts of a records prefix: the probe, fluid-binding,
/// world-binding and relation-entry counts a header names, unbounded.
pub(super) fn prefix_counts(header: &[u8]) -> Result<[u64; 4]> {
    let mut r = Reader {
        data: header,
        offset: 0,
    };
    r.take(2 + 4 * 7, "header")?;
    let probes = u64::from(r.u32("probe count")?);
    let fluid = u64::from(r.u32("fluid binding count")?);
    let world = u64::from(r.u32("world binding count")?);
    r.take(4 * 5, "header")?;
    let entries = u64::from(r.u32("relation entry count")?);
    Ok([probes, fluid, world, entries])
}

/// Bytes of a records prefix holding these counts, `None` on overflow.
pub(super) fn prefix_len([probes, fluid, world, entries]: [u64; 4]) -> Option<u64> {
    (HEADER_SIZE as u64)
        .checked_add(probes.checked_mul(PROBE_SIZE as u64)?)?
        .checked_add(fluid.checked_mul(FLUID_BINDING_SIZE as u64)?)?
        .checked_add(world.checked_mul(WORLD_BINDING_SIZE as u64)?)?
        .checked_add(probes.checked_add(1)?.checked_mul(4)?)?
        .checked_add(entries.checked_mul(4)?)
}

/// Decode exactly `prefix`, a section's header, records, bindings and
/// relation, with every refusal [`ReflectionProbesSection::from_bytes`]
/// makes before the tile regions.
pub(super) fn decode_prefix(prefix: &[u8]) -> Result<Head> {
    let mut r = Reader {
        data: prefix,
        offset: 0,
    };
    let head = decode_head(&mut r)?;
    if r.offset != prefix.len() {
        return invalid(format!(
            "records prefix of {} bytes, the header names {}",
            prefix.len(),
            r.offset
        ));
    }
    Ok(head)
}

/// Everything a section holds before its tile regions, checked.
pub(super) struct Head {
    tile_border: u32,
    atlas_format: u32,
    distance_format: u32,
    water: ClassHeader,
    world: ClassHeader,
    water_count: usize,
    world_count: usize,
    water_pool_bound: u32,
    world_pool_bound: u32,
    reflection_distance: f32,
    probes: Vec<ReflectionProbeRecord>,
    fluid_bindings: Vec<ReflectionProbeFluidBinding>,
    world_bindings: Vec<ReflectionProbeWorldBinding>,
    relation: ReflectionProbeRelation,
}

impl Head {
    /// `class`'s tile count, one colour chain's bytes and one distance
    /// tile's bytes; zeros for a class holding no tile.
    pub(super) fn class_region(&self, class: ReflectionProbeClass) -> (usize, usize, usize) {
        let (header, count) = match class {
            ReflectionProbeClass::Water => (&self.water, self.water_count),
            ReflectionProbeClass::World => (&self.world, self.world_count),
        };
        (
            count,
            header.chain_bytes(count, self.atlas_format),
            header.distance_bytes(count, self.distance_format),
        )
    }

    /// The section without tile bytes: each class's edge and mip count, no
    /// colour or distance byte.
    pub(super) fn into_records_only(self) -> ReflectionProbesSection {
        let class = |header: &ClassHeader| ReflectionProbeClassTiles {
            tile_dimension: header.dimension,
            colour_mip_count: header.mips,
            colour: Vec::new(),
            distances: Vec::new(),
        };
        let (water, world) = (class(&self.water), class(&self.world));
        self.into_section(water, world)
    }

    fn into_section(
        self,
        water: ReflectionProbeClassTiles,
        world: ReflectionProbeClassTiles,
    ) -> ReflectionProbesSection {
        ReflectionProbesSection {
            tile_border: self.tile_border,
            atlas_format: self.atlas_format,
            distance_format: self.distance_format,
            water,
            world,
            water_pool_bound: self.water_pool_bound,
            world_pool_bound: self.world_pool_bound,
            reflection_distance: self.reflection_distance,
            probes: self.probes,
            fluid_bindings: self.fluid_bindings,
            world_bindings: self.world_bindings,
            relation: self.relation,
        }
    }
}

/// The header, records, bindings and relation, with every refusal
/// [`ReflectionProbesSection::from_bytes`] lists but the tile regions'.
fn decode_head(r: &mut Reader<'_>) -> Result<Head> {
    let version = r.u16("version")?;
    if version != REFLECTION_PROBES_VERSION {
        return Err(ReflectionProbesError::VersionMismatch {
            version,
            expected: REFLECTION_PROBES_VERSION,
        });
    }
    let water_dimension = r.u32("water tile dimension")?;
    let tile_border = r.u32("tile border")?;
    let atlas_format = r.u32("atlas format")?;
    let water_mips = r.u32("water colour mip count")?;
    let distance_format = r.u32("distance format")?;
    let lights_per_probe = r.u32("lights per probe")? as usize;
    let lobe_count = r.u32("lobe count")? as usize;
    let probe_count = r.bounded_count("probe count", PROBE_SIZE)?;
    let fluid_binding_count = r.u32("fluid binding count")? as usize;
    let world_binding_count = r.u32("world binding count")? as usize;
    let world_dimension = r.u32("world tile dimension")?;
    let world_mips = r.u32("world colour mip count")?;
    let water_pool_bound = r.u32("water pool bound")?;
    let world_pool_bound = r.u32("world pool bound")?;
    let reflection_distance = r.finite_f32("reflection distance")?;
    let relation_entries = r.u32("relation entry count")? as usize;
    if tile_border != REFLECTION_PROBE_TILE_BORDER {
        return invalid(format!(
            "tile border {tile_border}; the octahedral convention is {REFLECTION_PROBE_TILE_BORDER}"
        ));
    }
    if reflection_probe_tile_bytes(atlas_format, 4).is_none() {
        return invalid(format!("unknown atlas format {atlas_format}"));
    }
    if reflection_probe_distance_tile_bytes(distance_format, 4).is_none() {
        return invalid(format!("unknown distance format {distance_format}"));
    }
    if lights_per_probe != REFLECTION_PROBE_LIGHTS_PER_PROBE
        || lobe_count != REFLECTION_PROBE_LOBE_COUNT
    {
        return invalid(format!(
            "{lights_per_probe} lights × {lobe_count} lobes per probe; this engine reads \
             {REFLECTION_PROBE_LIGHTS_PER_PROBE} × {REFLECTION_PROBE_LOBE_COUNT}"
        ));
    }
    if reflection_distance < 0.0 {
        return invalid(format!(
            "reflection distance {reflection_distance} is negative"
        ));
    }
    let water = ClassHeader::check(ReflectionProbeClass::Water, water_dimension, water_mips)?;
    let world = ClassHeader::check(ReflectionProbeClass::World, world_dimension, world_mips)?;
    if probe_count == 0 {
        return invalid("no probes; a level without probes omits the section".into());
    }
    let mut probes = Vec::with_capacity(probe_count);
    for p in 0..probe_count {
        probes.push(read_probe(r, p)?);
    }
    let water_count = check_tile_indices(&probes, ReflectionProbeClass::Water)?;
    let world_count = check_tile_indices(&probes, ReflectionProbeClass::World)?;
    for (class, count, bound, header) in [
        (
            ReflectionProbeClass::Water,
            water_count,
            water_pool_bound,
            &water,
        ),
        (
            ReflectionProbeClass::World,
            world_count,
            world_pool_bound,
            &world,
        ),
    ] {
        if bound as usize > count {
            return invalid(format!(
                "{class} pool bound {bound} is past the {count} {class} tiles"
            ));
        }
        if count > 0 && header.dimension == 0 {
            return invalid(format!(
                "{count} {class} tiles in a class with no tile edge"
            ));
        }
    }

    let fluid_bindings = read_fluid_bindings(r, fluid_binding_count, probe_count)?;
    let world_bindings = read_world_bindings(r, world_binding_count, probe_count)?;
    check_class_bindings(&probes, &fluid_bindings, &world_bindings)?;

    let relation = read_relation(r, probe_count, relation_entries)?;
    if relation.is_empty() && (water_pool_bound, world_pool_bound) != (0, 0) {
        return Err(ReflectionProbesError::EmptyRelationWithBound {
            water: water_pool_bound,
            world: world_pool_bound,
        });
    }
    Ok(Head {
        tile_border,
        atlas_format,
        distance_format,
        water,
        world,
        water_count,
        world_count,
        water_pool_bound,
        world_pool_bound,
        reflection_distance,
        probes,
        fluid_bindings,
        world_bindings,
        relation,
    })
}

/// One class's header fields, checked.
struct ClassHeader {
    class: ReflectionProbeClass,
    dimension: u32,
    mips: u32,
}

impl ClassHeader {
    /// A class holding no tile writes 0 and 0; any other edge is a multiple
    /// of 4 in 4..=`MAX_TILE_DIMENSION` carrying a whole chain.
    fn check(class: ReflectionProbeClass, dimension: u32, mips: u32) -> Result<Self> {
        if (dimension, mips) != (0, 0) {
            if dimension < 4 || !dimension.is_multiple_of(4) || dimension > MAX_TILE_DIMENSION {
                return invalid(format!(
                    "{class} tile dimension {dimension} must be a multiple of 4 in \
                     4..={MAX_TILE_DIMENSION}"
                ));
            }
            if !reflection_probe_colour_mips_valid(dimension, mips) {
                return Err(ReflectionProbesError::ColourMipCount {
                    count: mips,
                    tile_dimension: dimension,
                });
            }
        }
        Ok(Self {
            class,
            dimension,
            mips,
        })
    }

    /// Bytes of one colour chain; 0 for a class holding no tile.
    fn chain_bytes(&self, count: usize, atlas_format: u32) -> usize {
        if count == 0 {
            return 0;
        }
        reflection_probe_colour_chain_bytes(atlas_format, self.dimension, self.mips)
            .expect("the format and the chain were checked")
    }

    /// Bytes of one distance tile; 0 for a class holding no tile.
    fn distance_bytes(&self, count: usize, distance_format: u32) -> usize {
        if count == 0 {
            return 0;
        }
        reflection_probe_distance_tile_bytes(distance_format, self.dimension)
            .expect("the distance format was checked")
    }

    /// The class's colour region, then its distance region, `count` tiles
    /// each.
    fn read_region(
        &self,
        r: &mut Reader<'_>,
        count: usize,
        atlas_format: u32,
        distance_format: u32,
    ) -> Result<ReflectionProbeClassTiles> {
        let class = self.class;
        let colour = r
            .take(
                count * self.chain_bytes(count, atlas_format),
                &format!("{class} colour region"),
            )?
            .to_vec();
        let distances = r
            .take(
                count * self.distance_bytes(count, distance_format),
                &format!("{class} distance region"),
            )?
            .to_vec();
        if let Some(texel) = negative_or_non_finite_distance_texel(&distances) {
            return invalid(format!(
                "{class} distance region holds a negative or non-finite value at texel {texel}"
            ));
        }
        Ok(ReflectionProbeClassTiles {
            tile_dimension: self.dimension,
            colour_mip_count: self.mips,
            colour,
            distances,
        })
    }
}

/// `class`'s tile count, after checking every probe's index in it lies below
/// that count and names its own tile.
fn check_tile_indices(
    probes: &[ReflectionProbeRecord],
    class: ReflectionProbeClass,
) -> Result<usize> {
    let count = probes
        .iter()
        .filter(|probe| probe.tile(class).is_some())
        .count();
    let mut taken = vec![false; count];
    for (probe, record) in probes.iter().enumerate() {
        let Some(tile) = record.tile(class) else {
            continue;
        };
        let Some(slot) = taken.get_mut(tile as usize) else {
            return Err(ReflectionProbesError::TileIndexPastRegion {
                class,
                probe,
                tile,
                count,
            });
        };
        if std::mem::replace(slot, true) {
            return Err(ReflectionProbesError::TileIndexReused { class, probe, tile });
        }
    }
    Ok(count)
}

/// Each probe holds a tile in a class exactly when it binds a face of it:
/// its water faces read its water tile, its world faces its world tile.
fn check_class_bindings(
    probes: &[ReflectionProbeRecord],
    fluid: &[ReflectionProbeFluidBinding],
    world: &[ReflectionProbeWorldBinding],
) -> Result<()> {
    let mut binds_fluid = vec![false; probes.len()];
    let mut binds_world = vec![false; probes.len()];
    for binding in fluid {
        binds_fluid[binding.probe as usize] = true;
    }
    for binding in world {
        binds_world[binding.probe as usize] = true;
    }
    for (p, probe) in probes.iter().enumerate() {
        for (class, binds) in [
            (ReflectionProbeClass::Water, binds_fluid[p]),
            (ReflectionProbeClass::World, binds_world[p]),
        ] {
            match (probe.tile(class).is_some(), binds) {
                (true, false) => {
                    return invalid(format!(
                        "probe {p} holds a {class} tile but binds no {class} face"
                    ));
                }
                (false, true) => {
                    return invalid(format!(
                        "probe {p} binds a {class} face but holds no {class} tile"
                    ));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The offset table and the cell list. An all-zero table with no entries is
/// the empty relation, decoded as [`ReflectionProbeRelation::default`].
fn read_relation(
    r: &mut Reader<'_>,
    probe_count: usize,
    entries: usize,
) -> Result<ReflectionProbeRelation> {
    r.check_count("relation offset count", probe_count + 1, 4)?;
    let mut offsets = Vec::with_capacity(probe_count + 1);
    for p in 0..=probe_count {
        offsets.push(r.u32(&format!("relation offset {p}"))?);
    }
    r.check_count("relation entry count", entries, 4)?;
    let mut cells = Vec::with_capacity(entries);
    for e in 0..entries {
        cells.push(r.u32(&format!("relation entry {e}"))?);
    }
    let relation = ReflectionProbeRelation { offsets, cells };
    relation.check_structure(probe_count)?;
    if relation.is_empty() {
        return Ok(ReflectionProbeRelation::default());
    }
    Ok(relation)
}

fn read_fluid_bindings(
    r: &mut Reader<'_>,
    count: usize,
    probe_count: usize,
) -> Result<Vec<ReflectionProbeFluidBinding>> {
    r.check_count("fluid binding count", count, FLUID_BINDING_SIZE)?;
    let mut bindings: Vec<ReflectionProbeFluidBinding> = Vec::with_capacity(count);
    for index in 0..count {
        let binding = ReflectionProbeFluidBinding {
            volume: r.u32(&format!("fluid binding {index} volume"))?,
            face: r.u32(&format!("fluid binding {index} face"))?,
            probe: r.u32(&format!("fluid binding {index} probe"))?,
        };
        check_probe(BindingList::Fluid, index, binding.probe, probe_count)?;
        if let Some(previous) = bindings.last() {
            let (volume, face) = (binding.volume, binding.face);
            if (volume, face) == (previous.volume, previous.face) {
                return Err(ReflectionProbesError::FluidFaceBoundTwice { volume, face });
            }
            if (volume, face) < (previous.volume, previous.face) {
                return Err(ReflectionProbesError::FluidBindingOrder {
                    index,
                    volume,
                    face,
                });
            }
        }
        bindings.push(binding);
    }
    Ok(bindings)
}

fn read_world_bindings(
    r: &mut Reader<'_>,
    count: usize,
    probe_count: usize,
) -> Result<Vec<ReflectionProbeWorldBinding>> {
    r.check_count("world binding count", count, WORLD_BINDING_SIZE)?;
    let mut bindings: Vec<ReflectionProbeWorldBinding> = Vec::with_capacity(count);
    for index in 0..count {
        let binding = ReflectionProbeWorldBinding {
            face: r.u32(&format!("world binding {index} face"))?,
            probe: r.u32(&format!("world binding {index} probe"))?,
        };
        check_probe(BindingList::World, index, binding.probe, probe_count)?;
        if let Some(previous) = bindings.last() {
            let face = binding.face;
            if face == previous.face {
                return Err(ReflectionProbesError::WorldFaceBoundTwice { face });
            }
            if face < previous.face {
                return Err(ReflectionProbesError::WorldBindingOrder { index, face });
            }
        }
        bindings.push(binding);
    }
    Ok(bindings)
}

fn check_probe(list: BindingList, index: usize, probe: u32, probe_count: usize) -> Result<()> {
    if probe as usize >= probe_count {
        return Err(ReflectionProbesError::BindingProbePastCount {
            list,
            index,
            probe,
            probe_count,
        });
    }
    Ok(())
}

/// Sign bit clear and exponent not all ones: a finite f16 at or above zero.
fn f16_bits_are_finite_non_negative(bits: u16) -> bool {
    bits & 0x8000 == 0 && bits & 0x7C00 != 0x7C00
}

/// The first texel of little-endian f16 `distances` that is negative (−0.0
/// included) or not finite, as the decoder refuses; `None` when every texel
/// is a stored distance.
pub(super) fn negative_or_non_finite_distance_texel(distances: &[u8]) -> Option<usize> {
    let (texels, _) = distances.as_chunks::<2>();
    texels
        .iter()
        .position(|bits| !f16_bits_are_finite_non_negative(u16::from_le_bytes(*bits)))
}

fn read_probe(r: &mut Reader<'_>, p: usize) -> Result<ReflectionProbeRecord> {
    let what = format!("probe {p}");
    let source_entity = r.u32(&format!("{what} source entity"))?;
    let box_min = r.finite_vec3(&format!("{what} box min"))?;
    let box_max = r.finite_vec3(&format!("{what} box max"))?;
    let capture_point = r.finite_vec3(&format!("{what} capture point"))?;
    let water_tile = r.u32(&format!("{what} water tile"))?;
    let world_tile = r.u32(&format!("{what} world tile"))?;
    if (0..3).any(|axis| box_min[axis] > box_max[axis]) {
        return invalid(format!("{what} box min exceeds max"));
    }
    if (0..3).any(|axis| !(box_min[axis]..=box_max[axis]).contains(&capture_point[axis])) {
        return invalid(format!("{what} capture point lies outside its box"));
    }
    let mut lights = [ReflectionProbeLightShare::UNUSED; REFLECTION_PROBE_LIGHTS_PER_PROBE];
    for (k, light) in lights.iter_mut().enumerate() {
        let what = format!("{what} light {k}");
        light.roster_index = r.u32(&format!("{what} roster index"))?;
        light.reference = r.finite_vec3(&format!("{what} reference"))?;
        if light.reference.iter().any(|channel| *channel < 0.0) {
            return invalid(format!("{what} reference is negative"));
        }
        for (l, lobe) in light.shares.iter_mut().enumerate() {
            *lobe = r.finite_vec3(&format!("{what} lobe {l} share"))?;
            if lobe.iter().any(|share| !(0.0..=1.0).contains(share)) {
                return invalid(format!("{what} lobe {l} share lies outside 0..=1"));
            }
        }
        if !light.is_used() && *light != ReflectionProbeLightShare::UNUSED {
            return invalid(format!("{what} is unused but carries values"));
        }
    }
    for (k, light) in lights
        .iter()
        .enumerate()
        .filter(|(_, light)| light.is_used())
    {
        if let Some(first) = lights[..k]
            .iter()
            .position(|earlier| earlier.roster_index == light.roster_index)
        {
            return invalid(format!(
                "{what} lights {first} and {k} both name animated light {}",
                light.roster_index
            ));
        }
    }
    Ok(ReflectionProbeRecord {
        source_entity,
        box_min,
        box_max,
        capture_point,
        water_tile,
        world_tile,
        lights,
    })
}

fn invalid<T>(message: String) -> Result<T> {
    Err(ReflectionProbesError::Invalid(message))
}

fn count(out: &mut Vec<u8>, n: usize) {
    let n = u32::try_from(n).expect("reflection probe counts fit the PRL u32 field");
    u32_out(out, n);
}

fn u32_out(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn vec3(out: &mut Vec<u8>, value: [f32; 3]) {
    for v in value {
        out.extend_from_slice(&v.to_le_bytes());
    }
}

struct Reader<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize, what: &str) -> Result<&'a [u8]> {
        let end = self
            .offset
            .checked_add(n)
            .filter(|end| *end <= self.data.len())
            .ok_or_else(|| ReflectionProbesError::Truncated {
                what: what.to_string(),
            })?;
        let slice = &self.data[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    fn u16(&mut self, what: &str) -> Result<u16> {
        let b = self.take(2, what)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self, what: &str) -> Result<u32> {
        let b = self.take(4, what)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn finite_f32(&mut self, what: &str) -> Result<f32> {
        let value = f32::from_bits(self.u32(what)?);
        if !value.is_finite() {
            return invalid(format!("{what} is not finite"));
        }
        Ok(value)
    }

    fn finite_vec3(&mut self, what: &str) -> Result<[f32; 3]> {
        Ok([
            self.finite_f32(what)?,
            self.finite_f32(what)?,
            self.finite_f32(what)?,
        ])
    }

    /// Refuse a count whose elements, each at least `min_element_size`
    /// bytes, the remaining bytes cannot hold, before anything is allocated.
    fn check_count(&self, what: &str, n: usize, min_element_size: usize) -> Result<()> {
        let remaining = self.data.len() - self.offset;
        if n > remaining / min_element_size {
            return invalid(format!(
                "{what} {n} exceeds what the remaining {remaining} bytes can hold"
            ));
        }
        Ok(())
    }

    fn bounded_count(&mut self, what: &str, min_element_size: usize) -> Result<usize> {
        let n = self.u32(what)? as usize;
        self.check_count(what, n, min_element_size)?;
        Ok(n)
    }
}
