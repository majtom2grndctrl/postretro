// Entry format: the integrity-checked header, atomic staged writes, and validated reads.
// See: context/lib/build_pipeline.md §Build Cache (Entry format)

use std::fs;
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering as AtomicOrdering;

#[cfg(test)]
use super::CacheTestAccess;
use super::{
    CacheKey, ENTRY_MAGIC, HASH_BYTES, HEADER_BYTES, LENGTH_PREFIX_BYTES, STAGE_COUNTER,
    STREAM_BUFFER_BYTES, StageCache, hex_encode,
};
#[cfg(test)]
use std::collections::HashMap;

impl StageCache {
    /// Load and validate an entry. Missing entries return `None` silently.
    /// Corrupted entries (short read, length mismatch, hash mismatch) log a
    /// warning and return `None` so the stage falls through to a rebuild.
    ///
    /// A hit is recorded in this build's use journal, which is what keeps a
    /// long-stable entry (hit every build, never rewritten) from eviction; the
    /// read takes one open and never touches the entry's mtime.
    pub fn get(&self, key: &CacheKey) -> Option<Vec<u8>> {
        #[cfg(test)]
        self.record_test_read_attempt(key);
        let payload = read_entry_file(&self.entry_path(key))?;
        self.record_live_entry(key, HEADER_BYTES as u64 + payload.len() as u64);
        #[cfg(test)]
        self.record_test_read_hit(key);
        Some(payload)
    }

    /// Write an entry atomically. Best-effort: any error is logged and
    /// swallowed so a flaky cache directory cannot break a build.
    ///
    /// The entry is staged to a per-writer `<digest>.<pid>-<n>.tmp` and renamed
    /// into place, without a sync: a killed or torn write leaves a temp file or
    /// a hash mismatch, so the next build misses rather than hits wrong.
    pub fn put(&self, key: &CacheKey, bytes: &[u8]) {
        self.put_reporting(key, bytes);
    }

    /// [`Self::put`], reporting whether the entry was published.
    pub(super) fn put_reporting(&self, key: &CacheKey, bytes: &[u8]) -> bool {
        self.publish(key, bytes.len() as u64, |tmp_path| {
            write_entry_file(tmp_path, bytes)
        })
    }

    /// Write an entry atomically without requiring one contiguous payload.
    ///
    /// `write_payload` streams exactly `payload_len` bytes into the staged
    /// entry. The cache computes the same payload hash as [`Self::put`], then
    /// patches it into the reserved header before publishing.
    /// Length mismatches and I/O failures follow `put`'s best-effort logging
    /// and cleanup behavior.
    pub fn put_streamed(
        &self,
        key: &CacheKey,
        payload_len: u64,
        write_payload: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) {
        self.put_streamed_reporting(key, payload_len, write_payload);
    }

    /// [`Self::put_streamed`], reporting whether the entry was published.
    pub(super) fn put_streamed_reporting(
        &self,
        key: &CacheKey,
        payload_len: u64,
        write_payload: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> bool {
        #[cfg(test)]
        let write_payload = |writer: &mut dyn Write| {
            let mut observer = StreamedWriteObserver {
                writer,
                max_write: 0,
            };
            let result = write_payload(&mut observer);
            let mut accesses = self
                .test_accesses
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let access = accesses.entry(key.stage_id.clone()).or_default();
            access.streamed_writes += 1;
            access.max_streamed_write_bytes =
                access.max_streamed_write_bytes.max(observer.max_write);
            result
        };
        self.publish(key, payload_len, |tmp_path| {
            Self::write_streamed_entry(tmp_path, payload_len, write_payload)
        })
    }

    /// Stage an entry through `write_tmp`, then rename it into place.
    fn publish(
        &self,
        key: &CacheKey,
        payload_len: u64,
        write_tmp: impl FnOnce(&Path) -> io::Result<()>,
    ) -> bool {
        let published = publish_file(&self.entry_path(key), write_tmp);
        if published {
            self.record_live_entry(key, HEADER_BYTES as u64 + payload_len);
            #[cfg(test)]
            self.record_test_write(key);
        }
        published
    }

    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cross-bake tests, not the library test target.
    pub(crate) fn test_access(&self, stage_id: &str) -> CacheTestAccess {
        self.test_accesses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(stage_id)
            .copied()
            .unwrap_or_default()
    }

    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cross-bake tests, not the library test target.
    pub(crate) fn clear_test_accesses(&self) {
        self.test_accesses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clear();
    }

    /// Every stage's access tally, keyed by stage id.
    #[cfg(test)]
    #[allow(dead_code)] // Consumed by binary-only cache tests, not the library test target.
    pub(crate) fn test_accesses_by_stage(&self) -> HashMap<String, CacheTestAccess> {
        self.test_accesses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// The write buffer [`Self::put_streamed`] holds for a `payload_len`
    /// payload: never larger than the entry it writes, so a small entry
    /// holds no more than itself.
    pub(crate) fn stream_buffer_bytes(payload_len: u64) -> u64 {
        payload_len
            .saturating_add(HEADER_BYTES as u64)
            .min(STREAM_BUFFER_BYTES as u64)
    }

    fn write_streamed_entry(
        tmp_path: &Path,
        payload_len: u64,
        write_payload: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        let mut buffered = BufWriter::with_capacity(
            Self::stream_buffer_bytes(payload_len) as usize,
            fs::File::create(tmp_path)?,
        );
        // The hash is patched in once the payload has streamed through.
        buffered.write_all(&entry_header(
            payload_len,
            blake3::Hash::from_bytes([0; HASH_BYTES]),
        ))?;

        let (actual_len, hash) = {
            let mut payload_writer = HashingWriter::new(&mut buffered);
            write_payload(&mut payload_writer)?;
            payload_writer.flush()?;
            payload_writer.finish()
        };
        let mut file = buffered
            .into_inner()
            .map_err(io::IntoInnerError::into_error)?;
        if actual_len != payload_len {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "streamed cache payload length mismatch: declared={payload_len} actual={actual_len}"
                ),
            ));
        }

        file.seek(SeekFrom::Start(
            (ENTRY_MAGIC.len() + LENGTH_PREFIX_BYTES) as u64,
        ))?;
        file.write_all(hash.as_bytes())
    }

    #[cfg(test)]
    fn record_test_read_attempt(&self, key: &CacheKey) {
        self.test_accesses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(key.stage_id.clone())
            .or_default()
            .read_attempts += 1;
    }

    #[cfg(test)]
    fn record_test_read_hit(&self, key: &CacheKey) {
        self.test_accesses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(key.stage_id.clone())
            .or_default()
            .read_hits += 1;
    }

    #[cfg(test)]
    fn record_test_write(&self, key: &CacheKey) {
        self.test_accesses
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(key.stage_id.clone())
            .or_default()
            .writes += 1;
    }

    pub(super) fn entry_path(&self, key: &CacheKey) -> PathBuf {
        self.dir.join(hex_encode(&self.stored_digest(key)))
    }
}

/// Observe the actual serializer's writes before the cache's fixed buffer.
#[cfg(test)]
struct StreamedWriteObserver<'a> {
    writer: &'a mut dyn Write,
    max_write: usize,
}

#[cfg(test)]
impl Write for StreamedWriteObserver<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.max_write = self.max_write.max(bytes.len());
        self.writer.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

/// Read and validate one entry-format file: format marker, length prefix and
/// blake3 digest. A missing file is `None` silently; a corrupt one warns and
/// is `None`, so its reader falls through to a rebuild. Touches no mtime and
/// records no use.
pub(super) fn read_entry_file(path: &Path) -> Option<Vec<u8>> {
    let mut file = match fs::File::open(path) {
        Ok(f) => f,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
        Err(err) => {
            log::warn!("[cache] failed to open {}: {err}", path.display());
            return None;
        }
    };

    let mut header = [0u8; HEADER_BYTES];
    if let Err(err) = file.read_exact(&mut header) {
        log::warn!("[cache] entry {} header read failed: {err}", path.display());
        return None;
    }

    if header[..ENTRY_MAGIC.len()] != ENTRY_MAGIC {
        log::warn!(
            "[cache] entry {} uses an obsolete header, rebuilding",
            path.display()
        );
        return None;
    }

    let length_start = ENTRY_MAGIC.len();
    let length_end = length_start + LENGTH_PREFIX_BYTES;
    let declared_len = u64::from_le_bytes(
        header[length_start..length_end]
            .try_into()
            .expect("header length slice is exactly u64 wide"),
    );
    let stored_hash: [u8; HASH_BYTES] = header[length_end..]
        .try_into()
        .expect("header slice is exactly HASH_BYTES wide");

    let actual_len = match file.metadata() {
        Ok(metadata) => metadata.len().saturating_sub(HEADER_BYTES as u64),
        Err(err) => {
            log::warn!(
                "[cache] entry {} metadata read failed: {err}",
                path.display()
            );
            return None;
        }
    };
    if actual_len != declared_len {
        log::warn!(
            "[cache] entry {} length mismatch: header={declared_len} actual={actual_len}",
            path.display(),
        );
        return None;
    }
    let declared_len = match usize::try_from(declared_len) {
        Ok(length) => length,
        Err(_) => {
            log::warn!(
                "[cache] entry {} length exceeds this platform's address space",
                path.display()
            );
            return None;
        }
    };

    let mut payload = Vec::with_capacity(declared_len);
    if let Err(err) = file.read_to_end(&mut payload) {
        log::warn!(
            "[cache] entry {} payload read failed: {err}",
            path.display()
        );
        return None;
    }

    if payload.len() != declared_len {
        log::warn!(
            "[cache] entry {} length mismatch: header={declared_len} actual={}",
            path.display(),
            payload.len()
        );
        return None;
    }

    let computed_hash = blake3::hash(&payload);
    if computed_hash.as_bytes() != &stored_hash {
        log::warn!("[cache] entry {} hash mismatch, ignoring", path.display());
        return None;
    }

    Some(payload)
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

/// Write `bytes` as one entry-format file: header, then payload.
pub(super) fn write_entry_file(tmp_path: &Path, bytes: &[u8]) -> io::Result<()> {
    let header = entry_header(bytes.len() as u64, blake3::hash(bytes));
    let mut file = fs::File::create(tmp_path)?;
    file.write_all(&header)?;
    file.write_all(bytes)
}

/// Entry header: format marker, payload length, payload hash.
fn entry_header(payload_len: u64, hash: blake3::Hash) -> [u8; HEADER_BYTES] {
    let mut header = [0u8; HEADER_BYTES];
    header[..ENTRY_MAGIC.len()].copy_from_slice(&ENTRY_MAGIC);
    let length_end = ENTRY_MAGIC.len() + LENGTH_PREFIX_BYTES;
    header[ENTRY_MAGIC.len()..length_end].copy_from_slice(&payload_len.to_le_bytes());
    header[length_end..].copy_from_slice(hash.as_bytes());
    header
}

struct HashingWriter<'a> {
    file: &'a mut BufWriter<fs::File>,
    hasher: blake3::Hasher,
    bytes_written: u64,
}

impl<'a> HashingWriter<'a> {
    fn new(file: &'a mut BufWriter<fs::File>) -> Self {
        Self {
            file,
            hasher: blake3::Hasher::new(),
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
