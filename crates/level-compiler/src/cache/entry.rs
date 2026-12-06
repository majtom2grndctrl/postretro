// Stage entries: get, put and streamed put, each recorded in this build's use set at its size on disk.
// See: context/lib/build_pipeline.md §Build Cache (Entry format)

use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(test)]
use super::CacheTestAccess;
// Re-exported for the sweep tests, which stage a chunk as `write_chunk` does.
pub(super) use super::entry_file::publish_file;
use super::entry_file::{
    EntryCodec, HEADER_BYTES, STREAM_BUFFER_BYTES, ZSTD_CODER_BYTES, read_entry_file_sized,
    write_entry_file, write_entry_file_streamed,
};
use super::{CacheKey, StageCache, hex_encode};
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
        let read = read_entry_file_sized(&self.entry_path(key))?;
        self.record_live_entry(key, read.file_bytes);
        #[cfg(test)]
        self.record_test_read_hit(key);
        Some(read.payload)
    }

    /// Write an entry atomically. Best-effort: any error is logged and
    /// swallowed so a flaky cache directory cannot break a build.
    ///
    /// The entry is staged to a per-writer `<digest>.<pid>-<n>.tmp` and renamed
    /// into place, without a sync: a killed or torn write leaves a temp file or
    /// a hash mismatch, so the next build misses rather than hits wrong. A
    /// payload past one 4 KiB block is stored zstd-coded
    /// ([`super::entry_file::EntryCodec::for_payload`]).
    pub fn put(&self, key: &CacheKey, bytes: &[u8]) {
        self.put_reporting(key, bytes);
    }

    /// [`Self::put`], reporting whether the entry was published.
    pub(super) fn put_reporting(&self, key: &CacheKey, bytes: &[u8]) -> bool {
        self.publish(key, |tmp_path| write_entry_file(tmp_path, bytes))
    }

    /// Write an entry atomically without requiring one contiguous payload.
    ///
    /// `write_payload` streams exactly `payload_len` raw bytes into the staged
    /// entry, coded on the way to disk. The same payload stores the same bytes
    /// as [`Self::put`].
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
        self.publish(key, |tmp_path| {
            write_entry_file_streamed(
                tmp_path,
                EntryCodec::for_payload(payload_len),
                payload_len,
                write_payload,
            )
        })
    }

    /// Stage an entry through `write_tmp`, which returns the file's size on
    /// disk, then rename it into place and count it at that size.
    fn publish(&self, key: &CacheKey, write_tmp: impl FnOnce(&Path) -> io::Result<u64>) -> bool {
        let mut file_bytes = 0;
        let published = publish_file(&self.entry_path(key), |tmp_path| {
            file_bytes = write_tmp(tmp_path)?;
            Ok(())
        });
        if published {
            self.record_live_entry(key, file_bytes);
            #[cfg(test)]
            self.record_test_write(key);
        }
        #[cfg(test)]
        if published && let Some(hook) = &self.test_seams.after_entry_write {
            hook(&key.stage_id);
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

    /// What [`Self::put_streamed`] holds beside the payload for a
    /// `payload_len` payload: its file buffer, never larger than the entry it
    /// writes, and for a coded payload the zstd encoder's context and buffers.
    #[allow(dead_code)] // The library target, which runs no SH stage, never prices one.
    pub(crate) fn stream_buffer_bytes(payload_len: u64) -> u64 {
        let file_buffer = payload_len
            .saturating_add(HEADER_BYTES as u64)
            .min(STREAM_BUFFER_BYTES as u64);
        match EntryCodec::for_payload(payload_len) {
            EntryCodec::Raw => file_buffer,
            EntryCodec::Zstd => file_buffer.saturating_add(ZSTD_CODER_BYTES),
        }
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
        self.test_seams
            .entry_writes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((
                key.stage_id.clone(),
                self.entry_path(key)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ));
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
