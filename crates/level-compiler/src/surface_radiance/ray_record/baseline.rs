// The measurement probe's baseline file: one cold bake's records, triangles and faces.
// See: context/lib/development_guide.md §6.4 (diagnostic gating)
//
// A diagnostic file, never a cache entry: Task 9 of local-edit-warm-builds
// owns the cache's chunked record format. Little-endian, unversioned past
// its magic, read whole.

use std::io::{self, BufWriter, Read, Write};
use std::path::Path;

use super::record::{PatchSampleKey, ProbeSampleKey, RayRecord, TriangleBox};
use crate::geometry::{StableFaceId, StableTriangleId};
use crate::sh_bake::ProbeLatticeCoord;

const MAGIC: &[u8; 8] = b"PRRAYRC2";

/// One face as the baseline saw it: identity, source brush and exact box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FaceRecord {
    pub(crate) id: StableFaceId,
    pub(crate) brush: Option<u32>,
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
}

/// One valid or invalid probe the baseline laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProbeEntry {
    pub(crate) key: ProbeSampleKey,
    pub(crate) valid: bool,
}

/// A cold bake's ray records and the geometry they were traced against.
/// Patch records run patch by patch, `patch_rays` each; probe records run
/// valid probe by valid probe, `probe_rays` each, and `probes` lists every
/// probe in ascending lattice coordinate. Keys sit apart from the
/// records, so the record arrays are 4 B per ray and nothing else.
pub(crate) struct Baseline {
    pub(crate) digest: [u8; 32],
    pub(crate) extent: f32,
    /// The probe spacing the probe keys' lattice coordinates are at.
    pub(crate) probe_spacing: f32,
    pub(crate) triangles: Vec<TriangleBox>,
    pub(crate) faces: Vec<FaceRecord>,
    pub(crate) patch_rays: u32,
    pub(crate) patch_keys: Vec<PatchSampleKey>,
    pub(crate) patch_records: Vec<RayRecord>,
    pub(crate) probe_rays: u32,
    pub(crate) probes: Vec<ProbeEntry>,
    pub(crate) probe_records: Vec<RayRecord>,
}

impl Baseline {
    pub(crate) fn record_bytes(&self) -> u64 {
        ((self.patch_records.len() + self.probe_records.len()) * size_of::<RayRecord>()) as u64
    }

    pub(crate) fn write(&self, path: &Path) -> io::Result<()> {
        let mut out = BufWriter::with_capacity(1 << 20, std::fs::File::create(path)?);
        out.write_all(MAGIC)?;
        out.write_all(&self.digest)?;
        out.write_all(&self.extent.to_le_bytes())?;
        out.write_all(&self.probe_spacing.to_le_bytes())?;
        out.write_all(&(self.triangles.len() as u64).to_le_bytes())?;
        for triangle in &self.triangles {
            write_triangle_id(&mut out, triangle.id)?;
            write_box(&mut out, triangle.min, triangle.max)?;
        }
        out.write_all(&(self.faces.len() as u64).to_le_bytes())?;
        for face in &self.faces {
            write_face_id(&mut out, face.id)?;
            out.write_all(&face.brush.unwrap_or(u32::MAX).to_le_bytes())?;
            write_box(&mut out, face.min, face.max)?;
        }
        out.write_all(&self.patch_rays.to_le_bytes())?;
        out.write_all(&(self.patch_keys.len() as u64).to_le_bytes())?;
        for key in &self.patch_keys {
            out.write_all(&key.face_geometry.to_le_bytes())?;
            out.write_all(&key.cell[0].to_le_bytes())?;
            out.write_all(&key.cell[1].to_le_bytes())?;
        }
        write_records(&mut out, &self.patch_records)?;
        out.write_all(&self.probe_rays.to_le_bytes())?;
        out.write_all(&(self.probes.len() as u64).to_le_bytes())?;
        for probe in &self.probes {
            for coord in probe.key.0.0 {
                out.write_all(&coord.to_le_bytes())?;
            }
            out.write_all(&[u8::from(probe.valid)])?;
        }
        write_records(&mut out, &self.probe_records)?;
        out.flush()
    }

    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?.read_to_end(&mut bytes)?;
        let mut cursor = Cursor {
            bytes: &bytes,
            at: 0,
        };
        if cursor.take(8)? != MAGIC {
            return Err(invalid("not a ray-record baseline"));
        }
        let digest: [u8; 32] = cursor.take(32)?.try_into().expect("32 bytes");
        let extent = cursor.f32()?;
        let probe_spacing = cursor.f32()?;
        let triangle_count = cursor.len()?;
        let mut triangles = Vec::with_capacity(triangle_count);
        for _ in 0..triangle_count {
            let id = cursor.triangle_id()?;
            let (min, max) = cursor.aabb()?;
            triangles.push(TriangleBox {
                id,
                offset: 0,
                min,
                max,
            });
        }
        let face_count = cursor.len()?;
        let mut faces = Vec::with_capacity(face_count);
        for _ in 0..face_count {
            let id = cursor.face_id()?;
            let brush = Some(cursor.u32()?).filter(|&b| b != u32::MAX);
            let (min, max) = cursor.aabb()?;
            faces.push(FaceRecord {
                id,
                brush,
                min,
                max,
            });
        }
        let patch_rays = cursor.u32()?;
        let patch_count = cursor.len()?;
        let mut patch_keys = Vec::with_capacity(patch_count);
        for _ in 0..patch_count {
            let face_geometry = cursor.u128()?;
            let cell = [cursor.u32()? as i32, cursor.u32()? as i32];
            patch_keys.push(PatchSampleKey {
                face_geometry,
                cell,
            });
        }
        let patch_records = cursor.records(patch_count * patch_rays as usize)?;
        let probe_rays = cursor.u32()?;
        let probe_count = cursor.len()?;
        let mut probes = Vec::with_capacity(probe_count);
        for _ in 0..probe_count {
            let coord = [cursor.u32()?, cursor.u32()?, cursor.u32()?].map(|c| c as i32);
            let key = ProbeSampleKey(ProbeLatticeCoord(coord));
            let valid = cursor.take(1)?[0] != 0;
            probes.push(ProbeEntry { key, valid });
        }
        let valid = probes.iter().filter(|p| p.valid).count();
        let probe_records = cursor.records(valid * probe_rays as usize)?;
        if cursor.at != bytes.len() {
            return Err(invalid("trailing bytes after the probe records"));
        }
        Ok(Self {
            digest,
            extent,
            probe_spacing,
            triangles,
            faces,
            patch_rays,
            patch_keys,
            patch_records,
            probe_rays,
            probes,
            probe_records,
        })
    }
}

fn write_face_id(out: &mut impl Write, id: StableFaceId) -> io::Result<()> {
    out.write_all(&id.geometry.to_le_bytes())?;
    out.write_all(&id.variant.to_le_bytes())
}

fn write_triangle_id(out: &mut impl Write, id: StableTriangleId) -> io::Result<()> {
    write_face_id(out, id.face)?;
    out.write_all(&id.ordinal.to_le_bytes())
}

fn write_box(out: &mut impl Write, min: [f32; 3], max: [f32; 3]) -> io::Result<()> {
    for c in min.into_iter().chain(max) {
        out.write_all(&c.to_le_bytes())?;
    }
    Ok(())
}

fn write_records(out: &mut impl Write, records: &[RayRecord]) -> io::Result<()> {
    for record in records {
        out.write_all(&record.0.to_le_bytes())?;
    }
    Ok(())
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> io::Result<&'a [u8]> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&end| end <= self.bytes.len());
        let end = end.ok_or_else(|| invalid("truncated ray-record baseline"))?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    fn f32(&mut self) -> io::Result<f32> {
        Ok(f32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("8 bytes"),
        ))
    }

    fn u128(&mut self) -> io::Result<u128> {
        Ok(u128::from_le_bytes(
            self.take(16)?.try_into().expect("16 bytes"),
        ))
    }

    fn len(&mut self) -> io::Result<usize> {
        usize::try_from(self.u64()?).map_err(|_| invalid("count past usize"))
    }

    fn face_id(&mut self) -> io::Result<StableFaceId> {
        Ok(StableFaceId {
            geometry: self.u128()?,
            variant: self.u64()?,
        })
    }

    fn triangle_id(&mut self) -> io::Result<StableTriangleId> {
        Ok(StableTriangleId {
            face: self.face_id()?,
            ordinal: self.u32()?,
        })
    }

    fn aabb(&mut self) -> io::Result<([f32; 3], [f32; 3])> {
        Ok((
            [self.f32()?, self.f32()?, self.f32()?],
            [self.f32()?, self.f32()?, self.f32()?],
        ))
    }

    fn records(&mut self, count: usize) -> io::Result<Vec<RayRecord>> {
        let bytes = self.take(
            count
                .checked_mul(4)
                .ok_or_else(|| invalid("record count"))?,
        )?;
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&chunk| RayRecord(u32::from_le_bytes(chunk)))
            .collect())
    }
}
