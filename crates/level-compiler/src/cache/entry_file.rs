// Entry file format: the integrity-checked header, the payload codec, atomic staged writes and validated reads.
// See: context/lib/build_pipeline.md §Build Cache (Entry format)
//
// Every file the cache writes in entry format goes through here: stage
// entries, ray-record manifests and their sidecars, and ray-record chunks.
// A stage entry's payload is stored zstd-coded once it outgrows one 4 KiB
// filesystem block ([`EntryCodec::for_payload`]); a chunk, already zstd-coded
// per chunk, is stored raw. Readers see the raw payload either way.
//
// Layout, little endian:
//   magic (4) | raw length u64 | blake3 digest (32) | stored payload
// The magic names the codec: `PRC3` raw, `PRZ3` zstd. The stored length is
// the file's size less the header. The digest covers the magic, the raw
// length and the stored payload, so a corrupt header field misses instead of
// steering a decode. A file in the format before payload coding (`PRC2`)
// misses quietly.

use std::fs;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::Ordering as AtomicOrdering;

use super::{HASH_BYTES, STAGE_COUNTER};

/// Format marker of an entry whose payload is stored raw. A file with neither
/// marker is a miss: `PRC2` entries predate payload coding, and anything
/// older predates the 64-bit length.
const RAW_MAGIC: [u8; 4] = *b"PRC3";
/// Format marker of an entry whose payload is one zstd frame.
const ZSTD_MAGIC: [u8; 4] = *b"PRZ3";
/// The format before payload coding: an expected miss after an upgrade.
const PREVIOUS_MAGIC: [u8; 4] = *b"PRC2";
const MAGIC_BYTES: usize = 4;
/// The raw payload length (u64 little endian).
const LENGTH_BYTES: usize = 8;
const RAW_LEN_OFFSET: usize = MAGIC_BYTES;
const HASH_OFFSET: usize = RAW_LEN_OFFSET + LENGTH_BYTES;
/// Combined header size in front of the stored payload on disk.
pub(super) const HEADER_BYTES: usize = HASH_OFFSET + HASH_BYTES;

/// Write buffer for an entry file, so a payload streamed in small pieces
/// reaches the file in few writes.
pub(super) const STREAM_BUFFER_BYTES: usize = 64 * 1024;

/// Payloads up to this many bytes are stored raw. A file this small already
/// fits one 4 KiB APFS/ext4 allocation block, so coding it saves no disk and
/// costs a zstd context per write; the many tiny entries (per-camera walks,
/// bake-time records, small manifests) stay a plain copy.
pub(super) const CODED_ABOVE_BYTES: u64 = 4096;

/// zstd level for coded payloads: level 3 codes a typical 7.5 MB lightmap
/// partition about 10–23× at roughly 1 GB/s and decodes it at about 3 GB/s,
/// so it costs milliseconds per entry beside its bake (measured when the codec was chosen).
const ZSTD_LEVEL: i32 = 3;

/// Upper bound on one zstd level-3 encoder's or decoder's context with its
/// in and out buffers: a 2 MiB window, its hash and chain tables, and 128 KiB
/// staging each way. A coded write or read holds one beside its payload;
/// `entry_file_tests` checks the bound against libzstd's own measure.
pub(super) const ZSTD_CODER_BYTES: u64 = 4 * 1024 * 1024;

/// How an entry's payload is stored on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EntryCodec {
    Raw,
    Zstd,
}

impl EntryCodec {
    /// A stage entry's codec, from its raw payload length alone, so a streamed
    /// write and a contiguous one of the same payload store the same bytes.
    pub(super) fn for_payload(raw_len: u64) -> Self {
        if raw_len > CODED_ABOVE_BYTES {
            Self::Zstd
        } else {
            Self::Raw
        }
    }

    fn magic(self) -> [u8; 4] {
        match self {
            Self::Raw => RAW_MAGIC,
            Self::Zstd => ZSTD_MAGIC,
        }
    }

    fn from_magic(magic: [u8; 4]) -> Option<Self> {
        match magic {
            RAW_MAGIC => Some(Self::Raw),
            ZSTD_MAGIC => Some(Self::Zstd),
            _ => None,
        }
    }
}

/// One entry file read back: its raw payload, and the bytes the file holds
/// on disk (header plus stored payload), which budgets and records count.
pub(super) struct EntryRead {
    pub(super) payload: Vec<u8>,
    pub(super) file_bytes: u64,
}

/// The digest a header carries: magic, raw length, then the stored payload.
fn digest_hasher(codec: EntryCodec, raw_len: u64) -> blake3::Hasher {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&codec.magic());
    hasher.update(&raw_len.to_le_bytes());
    hasher
}

/// Read and validate one entry file: format marker, codec, lengths and
/// digest, then decode. A missing file is `None` silently; an older format is
/// `None` with an info line; a corrupt one warns and is `None`, so its reader
/// falls through to a rebuild. Never panics on file contents. Touches no
/// mtime and records no use.
pub(super) fn read_entry_file(path: &Path) -> Option<Vec<u8>> {
    read_entry_file_sized(path).map(|read| read.payload)
}

/// [`read_entry_file`], with the file's size on disk.
pub(super) fn read_entry_file_sized(path: &Path) -> Option<EntryRead> {
    let mut file = match fs::File::open(path) {
        Ok(f) => f,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
        Err(err) => {
            log::warn!("[cache] failed to open {}: {err}", path.display());
            return None;
        }
    };

    let mut header = [0u8; HEADER_BYTES];
    if let Err(err) = file.read_exact(&mut header[..MAGIC_BYTES]) {
        log::warn!("[cache] entry {} header read failed: {err}", path.display());
        return None;
    }
    let magic: [u8; 4] = header[..MAGIC_BYTES]
        .try_into()
        .expect("magic slice is exactly four bytes");
    let Some(codec) = EntryCodec::from_magic(magic) else {
        if magic == PREVIOUS_MAGIC {
            log::info!(
                "[cache] entry {} predates payload coding, rebuilding",
                path.display()
            );
        } else {
            log::warn!(
                "[cache] entry {} uses an obsolete header, rebuilding",
                path.display()
            );
        }
        return None;
    };
    if let Err(err) = file.read_exact(&mut header[MAGIC_BYTES..]) {
        log::warn!("[cache] entry {} header read failed: {err}", path.display());
        return None;
    }
    let raw_len = u64::from_le_bytes(
        header[RAW_LEN_OFFSET..HASH_OFFSET]
            .try_into()
            .expect("length field is exactly u64 wide"),
    );
    let stored_hash: [u8; HASH_BYTES] = header[HASH_OFFSET..]
        .try_into()
        .expect("header slice is exactly HASH_BYTES wide");

    let file_bytes = match file.metadata() {
        Ok(metadata) => metadata.len(),
        Err(err) => {
            log::warn!(
                "[cache] entry {} metadata read failed: {err}",
                path.display()
            );
            return None;
        }
    };
    let declared_stored = file_bytes.saturating_sub(HEADER_BYTES as u64);
    if codec == EntryCodec::Raw && raw_len != declared_stored {
        log::warn!(
            "[cache] entry {} length mismatch: header={raw_len} actual={declared_stored}",
            path.display(),
        );
        return None;
    }
    let (Ok(stored_len), Ok(raw_len_usize)) =
        (usize::try_from(declared_stored), usize::try_from(raw_len))
    else {
        log::warn!(
            "[cache] entry {} length exceeds this platform's address space",
            path.display()
        );
        return None;
    };

    let payload = match codec {
        EntryCodec::Raw => read_raw(&mut file, path, stored_len, codec, raw_len, &stored_hash)?,
        EntryCodec::Zstd => read_coded(&mut file, path, stored_len, raw_len_usize, &stored_hash)?,
    };
    Some(EntryRead {
        payload,
        file_bytes,
    })
}

/// A raw payload: read whole, then checked against the digest.
fn read_raw(
    file: &mut fs::File,
    path: &Path,
    stored_len: usize,
    codec: EntryCodec,
    raw_len: u64,
    stored_hash: &[u8; HASH_BYTES],
) -> Option<Vec<u8>> {
    let mut stored = Vec::with_capacity(stored_len);
    if let Err(err) = file.read_to_end(&mut stored) {
        log::warn!(
            "[cache] entry {} payload read failed: {err}",
            path.display()
        );
        return None;
    }
    if stored.len() != stored_len {
        log::warn!(
            "[cache] entry {} length mismatch: header={stored_len} actual={}",
            path.display(),
            stored.len()
        );
        return None;
    }
    let mut hasher = digest_hasher(codec, raw_len);
    hasher.update(&stored);
    if hasher.finalize().as_bytes() != stored_hash {
        log::warn!("[cache] entry {} hash mismatch, ignoring", path.display());
        return None;
    }
    Some(stored)
}

/// A coded payload, in two streamed passes so the stored bytes are never
/// resident beside the decoded ones: the first checks the digest, which
/// covers the raw length, so the second allocates only what the writer
/// declared and decodes into it. A frame that does not decode, or decodes to
/// any other length, misses.
fn read_coded(
    file: &mut fs::File,
    path: &Path,
    stored_len: usize,
    raw_len: usize,
    stored_hash: &[u8; HASH_BYTES],
) -> Option<Vec<u8>> {
    let mut hasher = digest_hasher(EntryCodec::Zstd, raw_len as u64);
    let mut buffer = vec![0u8; STREAM_BUFFER_BYTES];
    let mut hashed = 0usize;
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                hasher.update(&buffer[..read]);
                hashed += read;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) => {
                log::warn!(
                    "[cache] entry {} payload read failed: {err}",
                    path.display()
                );
                return None;
            }
        }
    }
    drop(buffer);
    if hashed != stored_len || hasher.finalize().as_bytes() != stored_hash {
        log::warn!("[cache] entry {} hash mismatch, ignoring", path.display());
        return None;
    }

    if let Err(err) = file.seek(SeekFrom::Start(HEADER_BYTES as u64)) {
        log::warn!("[cache] entry {} seek failed: {err}", path.display());
        return None;
    }
    let mut payload = Vec::with_capacity(raw_len);
    let decoded = zstd::stream::read::Decoder::with_buffer(io::BufReader::with_capacity(
        STREAM_BUFFER_BYTES,
        file.take(stored_len as u64),
    ))
    .map(zstd::stream::read::Decoder::single_frame)
    .and_then(|decoder| decoder.take(raw_len as u64 + 1).read_to_end(&mut payload));
    match decoded {
        Ok(len) if len == raw_len => Some(payload),
        Ok(len) => {
            log::warn!(
                "[cache] entry {} decoded to {len} bytes, expected {raw_len}, ignoring",
                path.display()
            );
            None
        }
        Err(err) => {
            log::warn!(
                "[cache] entry {} payload failed to decode ({err}), ignoring",
                path.display()
            );
            None
        }
    }
}

/// The raw payload length the entry file at `path` declares, from its header
/// alone: what a reader pricing the decode reads before it allocates. `None`
/// when the file is missing or not a current entry file.
pub(super) fn entry_file_raw_len(path: &Path) -> Option<u64> {
    let mut header = [0u8; HASH_OFFSET];
    fs::File::open(path).ok()?.read_exact(&mut header).ok()?;
    let magic: [u8; 4] = header[..MAGIC_BYTES].try_into().ok()?;
    EntryCodec::from_magic(magic)?;
    Some(u64::from_le_bytes(
        header[RAW_LEN_OFFSET..HASH_OFFSET].try_into().ok()?,
    ))
}

/// Stage a file through `write_tmp`, then rename it into place as
/// `final_path`. Best-effort: an error is logged, the stage removed, and
/// `false` returned.
pub(super) fn publish_file(
    final_path: &Path,
    write_tmp: impl FnOnce(&Path) -> io::Result<()>,
) -> bool {
    // The stage name is unique per writer, not per key: concurrent writers of
    // the same key (identical lights in one window) would otherwise truncate
    // each other's bytes and race the rename. The process id separates
    // processes sharing a cache directory; the counter separates writers
    // within one. The `.tmp` suffix is what the prune matches.
    let stage_id = STAGE_COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
    let tmp_path = final_path.with_extension(format!("{}-{stage_id}.tmp", std::process::id()));

    if let Err(err) = write_tmp(&tmp_path) {
        log::warn!(
            "[cache] failed to stage entry {}: {err}",
            tmp_path.display()
        );
        // Best-effort cleanup; ignore errors removing the partial file.
        let _ = fs::remove_file(&tmp_path);
        return false;
    }

    if let Err(err) = fs::rename(&tmp_path, final_path) {
        log::warn!(
            "[cache] failed to publish entry {}: {err}",
            final_path.display()
        );
        let _ = fs::remove_file(&tmp_path);
        return false;
    }
    true
}

/// Write `bytes` as one entry file, coded by [`EntryCodec::for_payload`].
/// Returns the file's size on disk.
pub(super) fn write_entry_file(tmp_path: &Path, bytes: &[u8]) -> io::Result<u64> {
    write_entry_file_as(tmp_path, EntryCodec::for_payload(bytes.len() as u64), bytes)
}

/// [`write_entry_file`] under an explicit codec: a ray-record chunk, already
/// zstd-coded, is stored raw.
pub(super) fn write_entry_file_as(
    tmp_path: &Path,
    codec: EntryCodec,
    bytes: &[u8],
) -> io::Result<u64> {
    write_entry_file_streamed(tmp_path, codec, bytes.len() as u64, |writer| {
        writer.write_all(bytes)
    })
}

/// Write one entry file whose `raw_len`-byte payload `write_payload` streams
/// in pieces, coded under `codec` on the way to disk. The header is patched in
/// once the payload has streamed through. A payload of any other length is an
/// error and publishes nothing. Returns the file's size on disk. Every entry
/// write, contiguous or streamed, takes this one path, so the same payload
/// stores the same bytes either way.
pub(super) fn write_entry_file_streamed(
    tmp_path: &Path,
    codec: EntryCodec,
    raw_len: u64,
    write_payload: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<u64> {
    let mut buffered = BufWriter::with_capacity(
        raw_len
            .saturating_add(HEADER_BYTES as u64)
            .min(STREAM_BUFFER_BYTES as u64) as usize,
        fs::File::create(tmp_path)?,
    );
    buffered.write_all(&[0u8; HEADER_BYTES])?;

    let (actual_raw, stored_len, hash) = {
        let mut stored_writer = HashingWriter::new(&mut buffered, digest_hasher(codec, raw_len));
        let actual_raw = match codec {
            EntryCodec::Raw => {
                let mut raw_writer = CountingWriter::new(&mut stored_writer);
                write_payload(&mut raw_writer)?;
                raw_writer.written
            }
            EntryCodec::Zstd => {
                let mut encoder =
                    zstd::stream::write::Encoder::new(&mut stored_writer, ZSTD_LEVEL)?;
                encoder.include_checksum(false)?;
                encoder.include_contentsize(true)?;
                encoder.set_pledged_src_size(Some(raw_len))?;
                let mut raw_writer = CountingWriter::new(&mut encoder);
                write_payload(&mut raw_writer)?;
                let written = raw_writer.written;
                if written != raw_len {
                    return Err(length_mismatch(raw_len, written));
                }
                encoder.finish()?;
                written
            }
        };
        stored_writer.flush()?;
        let (stored_len, hash) = stored_writer.finish();
        (actual_raw, stored_len, hash)
    };
    if actual_raw != raw_len {
        return Err(length_mismatch(raw_len, actual_raw));
    }

    let mut file = buffered
        .into_inner()
        .map_err(io::IntoInnerError::into_error)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&entry_header(codec, raw_len, hash))?;
    Ok(HEADER_BYTES as u64 + stored_len)
}

fn length_mismatch(declared: u64, actual: u64) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("streamed cache payload length mismatch: declared={declared} actual={actual}"),
    )
}

/// Entry header: format marker naming the codec, raw length, digest.
fn entry_header(codec: EntryCodec, raw_len: u64, hash: blake3::Hash) -> [u8; HEADER_BYTES] {
    let mut header = [0u8; HEADER_BYTES];
    header[..MAGIC_BYTES].copy_from_slice(&codec.magic());
    header[RAW_LEN_OFFSET..HASH_OFFSET].copy_from_slice(&raw_len.to_le_bytes());
    header[HASH_OFFSET..].copy_from_slice(hash.as_bytes());
    header
}

/// Hashes and counts the stored bytes on their way to the file.
struct HashingWriter<'a> {
    file: &'a mut BufWriter<fs::File>,
    hasher: blake3::Hasher,
    bytes_written: u64,
}

impl<'a> HashingWriter<'a> {
    fn new(file: &'a mut BufWriter<fs::File>, hasher: blake3::Hasher) -> Self {
        Self {
            file,
            hasher,
            bytes_written: 0,
        }
    }

    fn finish(self) -> (u64, blake3::Hash) {
        (self.bytes_written, self.hasher.finalize())
    }
}

impl Write for HashingWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.hasher.update(&bytes[..written]);
        self.bytes_written = self
            .bytes_written
            .checked_add(written as u64)
            .ok_or_else(|| io::Error::other("streamed cache payload length overflow"))?;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Counts the raw payload bytes a stage hands the entry.
struct CountingWriter<W: Write> {
    inner: W,
    written: u64,
}

impl<W: Write> CountingWriter<W> {
    fn new(inner: W) -> Self {
        Self { inner, written: 0 }
    }
}

impl<W: Write> Write for CountingWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(bytes)?;
        self.written = self
            .written
            .checked_add(written as u64)
            .ok_or_else(|| io::Error::other("streamed cache payload length overflow"))?;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Test only: the raw payload of the entry file at `path`, decoded as a
/// reader would see it.
#[cfg(test)]
#[allow(dead_code)] // Consumed by binary-only tests, not the library test target.
pub(crate) fn decode_entry_file_for_test(path: &Path) -> Option<Vec<u8>> {
    read_entry_file(path)
}
