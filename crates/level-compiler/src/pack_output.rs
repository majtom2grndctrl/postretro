// PRL output staging, publication, and read-back validation.
// Kept separate from section planning so callers can inspect descriptors before encoders are consumed.
use std::ffi::OsString;

use std::fs::{self, File, OpenOptions};
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use fs4::FileExt;

use postretro_level_format::cluster_directory::ClusterDirectoryValidationInputs;
use postretro_level_format::{SectionDescriptor, SectionId, write_prl_header_and_table};
use same_file::Handle as FileIdentity;

use super::lightmap_pool_bound::LightmapPoolReport;
use super::seam_share::SeamShareReport;
use super::sh_mandatory_bound::ShMandatoryReport;
use tempfile::{Builder as TempFileBuilder, NamedTempFile};

// Windows denies an atomic replacement while an indexer, sync client, or reader
// temporarily holds the destination without delete sharing. Keep the retry brief:
// a persistent lock or ACL problem still fails and discards the staged PRL.
const WINDOWS_PUBLISH_MAX_RETRIES: u32 = 5;
const WINDOWS_PUBLISH_RETRY_BASE_DELAY: Duration = Duration::from_millis(50);
const WINDOWS_ERROR_ACCESS_DENIED: i32 = 5;
const WINDOWS_ERROR_SHARING_VIOLATION: i32 = 32;
const WINDOWS_ERROR_LOCK_VIOLATION: i32 = 33;

#[path = "pack_output/readback.rs"]
mod readback;
use readback::validate_readback;

pub(super) type SectionWriter<'a> = Box<dyn FnOnce(&mut dyn Write) -> anyhow::Result<()> + 'a>;

pub(super) struct PlannedSection<'a> {
    pub(super) descriptor: SectionDescriptor,
    write: SectionWriter<'a>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct SectionFootprint {
    pub(super) section_id: u32,
    pub(super) section_name: Option<SectionId>,
    pub(super) payload_bytes: u64,
}

#[derive(Debug, PartialEq)]
pub(crate) struct PrlFootprint {
    pub(super) sections: Vec<SectionFootprint>,
    pub(super) payload_bytes: u64,
    /// The Build Summary's view of id 49's bound.
    pub(crate) sh_mandatory: ShMandatoryReport,
    /// The Build Summary's view of id 58 and the pools it sizes.
    pub(crate) lightmap_pool: LightmapPoolReport,
    /// The Build Summary's view of id 63's windows.
    pub(crate) seam_share: SeamShareReport,
    /// How the id-50 chunk memo served this build's chunks: the Packing
    /// stage's cached and fresh units.
    pub(crate) chunk_memo: super::ChunkMemoCounts,
}

/// What pack's pool bounds hand the Build Summary.
#[derive(Debug, Default)]
pub(super) struct BoundReports {
    pub(super) sh_mandatory: ShMandatoryReport,
    pub(super) lightmap_pool: LightmapPoolReport,
    pub(super) seam_share: SeamShareReport,
}

impl PrlFootprint {
    /// Summed payload bytes of the sections in `ids`; an absent section adds 0.
    pub(crate) fn payload_bytes_of(&self, ids: &[SectionId]) -> u64 {
        self.sections
            .iter()
            .filter(|section| section.section_name.is_some_and(|name| ids.contains(&name)))
            .map(|section| section.payload_bytes)
            .sum()
    }
}

/// Summarize the planned payloads without invoking their one-shot encoders.
pub(super) fn report_section_footprint(
    descriptors: &[SectionDescriptor],
    reports: BoundReports,
) -> PrlFootprint {
    let sections: Vec<_> = descriptors
        .iter()
        .map(|descriptor| SectionFootprint {
            section_id: descriptor.section_id,
            section_name: SectionId::from_u32(descriptor.section_id),
            payload_bytes: descriptor.byte_len,
        })
        .collect();
    let payload_bytes = sections.iter().map(|section| section.payload_bytes).sum();

    PrlFootprint {
        sections,
        payload_bytes,
        sh_mandatory: reports.sh_mandatory,
        lightmap_pool: reports.lightmap_pool,
        seam_share: reports.seam_share,
        chunk_memo: super::ChunkMemoCounts::default(),
    }
}

impl<'a> PlannedSection<'a> {
    /// Wrap an existing one-shot byte encoder for legacy section bodies.
    ///
    /// New payloads that already live in a spool may use [`Self::with_writer`]
    /// to write directly to the staged PRL without first materializing a second
    /// full `Vec<u8>`.
    pub(super) fn new(
        section_id: u32,
        version: u16,
        byte_len: usize,
        encode: impl FnOnce() -> anyhow::Result<Vec<u8>> + 'a,
    ) -> Self {
        let byte_len = u64::try_from(byte_len)
            .expect("usize section byte lengths must fit the PRL u64 descriptor field");
        Self::with_writer(section_id, version, byte_len, move |writer| {
            let bytes = encode()?;
            writer.write_all(&bytes)?;
            Ok(())
        })
    }

    /// Plan one exact-length payload that writes itself once to the staged PRL.
    pub(super) fn with_writer(
        section_id: u32,
        version: u16,
        byte_len: u64,
        write: impl FnOnce(&mut dyn Write) -> anyhow::Result<()> + 'a,
    ) -> Self {
        Self {
            descriptor: SectionDescriptor {
                section_id,
                version,
                byte_len,
            },
            write: Box::new(write),
        }
    }
}

#[cfg(test)]
pub(super) fn write_and_validate_sections(
    output: &Path,
    sections: Vec<PlannedSection<'_>>,
) -> anyhow::Result<()> {
    write_and_validate_sections_with_cluster_directory_validation(output, sections, None)
}

/// Write a staged PRL and validate its cluster directory against the finalized
/// compiler metadata that produced it.
pub(super) fn write_and_validate_sections_with_cluster_directory_validation(
    output: &Path,
    sections: Vec<PlannedSection<'_>>,
    cluster_directory_validation: Option<ClusterDirectoryValidationInputs<'_>>,
) -> anyhow::Result<()> {
    // Validate output directory exists before writing
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        anyhow::bail!("output directory does not exist: {}", parent.display());
    }
    let original_output = OutputIdentity::capture(output)?;

    let descriptors: Vec<_> = sections
        .iter()
        .map(|section| section.descriptor.clone())
        .collect();
    let file_name = output
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("output path has no file name: {}", output.display()))?;
    let mut temporary_output = StagedPrl::create(output, file_name)?;
    let write_result = (|| -> anyhow::Result<u64> {
        write_prl_header_and_table(temporary_output.file_mut(), &descriptors)?;
        for section in sections {
            let start = temporary_output.file_mut().stream_position()?;
            (section.write)(temporary_output.file_mut())?;
            let end = temporary_output.file_mut().stream_position()?;
            let actual_len = end.checked_sub(start).ok_or_else(|| {
                anyhow::anyhow!(
                    "section {} writer moved the staged PRL cursor backward",
                    section.descriptor.section_id,
                )
            })?;
            if actual_len != section.descriptor.byte_len {
                match SectionId::from_u32(section.descriptor.section_id) {
                    Some(section_id) => anyhow::bail!(
                        "section {section_id:?} (id {}) wrote {} bytes but its table declares {} bytes",
                        section.descriptor.section_id,
                        actual_len,
                        section.descriptor.byte_len,
                    ),
                    None => anyhow::bail!(
                        "unknown section {} wrote {} bytes but its table declares {} bytes",
                        section.descriptor.section_id,
                        actual_len,
                        section.descriptor.byte_len,
                    ),
                }
            }
        }
        temporary_output.file_mut().flush()?;
        let total_size = temporary_output.file().metadata()?.len();
        validate_readback(
            temporary_output.file_mut(),
            &descriptors,
            cluster_directory_validation,
        )?;
        Ok(total_size)
    })();
    let total_size = match write_result {
        Ok(total_size) => total_size,
        Err(error) => {
            return Err(failed_staging_error(
                temporary_output,
                format!("{error} after write failure"),
            ));
        }
    };
    publish_validated_output(temporary_output, output, original_output)?;
    log::info!("Wrote {} ({} bytes)", output.display(), total_size);
    log::info!("Read-back validation passed.");

    Ok(())
}

struct StagedPrl {
    temporary: NamedTempFile,
    identity: FileIdentity,
}

impl StagedPrl {
    fn create(output: &Path, file_name: &std::ffi::OsStr) -> anyhow::Result<Self> {
        let parent = output
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut prefix = OsString::from(".");
        prefix.push(file_name);
        prefix.push(".pack-");
        let mut temporary = TempFileBuilder::new()
            .prefix(&prefix)
            .suffix(".tmp")
            .tempfile_in(parent)
            .map_err(|error| {
                anyhow::anyhow!(
                    "failed to create temporary PRL beside {}: {error}",
                    output.display(),
                )
            })?;

        // Disable pathname-based Drop cleanup. Failed staging paths remain because
        // a checked name can be replaced before an unlink reaches the filesystem.
        temporary.disable_cleanup(true);
        let identity = FileIdentity::from_file(temporary.reopen()?).map_err(|error| {
            anyhow::anyhow!(
                "failed to identify temporary PRL {}: {error}",
                temporary.path().display(),
            )
        })?;

        Ok(Self {
            temporary,
            identity,
        })
    }

    fn path(&self) -> &Path {
        self.temporary.path()
    }

    fn file(&self) -> &File {
        self.temporary.as_file()
    }

    fn file_mut(&mut self) -> &mut File {
        self.temporary.as_file_mut()
    }

    fn ensure_path_is_owned(&self) -> anyhow::Result<()> {
        ensure_path_has_identity(self.path(), &self.identity, "temporary PRL")
    }

    fn discard(self) -> anyhow::Result<()> {
        // Cleanup is best effort. Re-check before unlink so a known replacement
        // remains intact; a failed check leaves the path for manual inspection.
        let path = self.path().to_path_buf();
        self.ensure_path_is_owned()?;
        self.temporary.close().map_err(|error| {
            anyhow::anyhow!("failed to remove temporary PRL {}: {error}", path.display(),)
        })
    }
}

fn failed_staging_error(staged: StagedPrl, failure: impl std::fmt::Display) -> anyhow::Error {
    let temporary_path = staged.path().to_path_buf();
    match staged.discard() {
        Ok(()) => anyhow::anyhow!("{failure}; temporary PRL discarded"),
        Err(cleanup_error) => anyhow::anyhow!(
            "{failure}; temporary PRL remains at {} because cleanup failed: {cleanup_error}",
            temporary_path.display(),
        ),
    }
}

fn retry_windows_publication<T, U>(
    mut staged: T,
    is_windows: bool,
    mut persist: impl FnMut(T) -> Result<U, (T, std::io::Error)>,
    mut sleep: impl FnMut(Duration),
) -> Result<U, (T, std::io::Error, u32)> {
    let mut retries = 0;
    loop {
        match persist(staged) {
            Ok(persisted) => return Ok(persisted),
            Err((returned_staged, error))
                if is_retryable_windows_publish_error(&error, is_windows)
                    && retries < WINDOWS_PUBLISH_MAX_RETRIES =>
            {
                let delay = WINDOWS_PUBLISH_RETRY_BASE_DELAY * (1_u32 << retries);
                retries += 1;
                sleep(delay);
                staged = returned_staged;
            }
            Err((returned_staged, error)) => return Err((returned_staged, error, retries)),
        }
    }
}

fn is_retryable_windows_publish_error(error: &std::io::Error, is_windows: bool) -> bool {
    is_windows
        && matches!(
            error.raw_os_error(),
            Some(
                WINDOWS_ERROR_ACCESS_DENIED
                    | WINDOWS_ERROR_SHARING_VIOLATION
                    | WINDOWS_ERROR_LOCK_VIOLATION
            )
        )
}

struct OutputPublishLock {
    _file: File,
}

impl OutputPublishLock {
    fn acquire(output: &Path) -> anyhow::Result<Self> {
        let lock_path = output_lock_path(output)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|error| {
                anyhow::anyhow!(
                    "failed to open PRL publication lock {}: {error}",
                    lock_path.display(),
                )
            })?;
        anyhow::ensure!(
            file.metadata()?.file_type().is_file(),
            "PRL publication lock {} is not a regular file",
            lock_path.display(),
        );
        let identity = FileIdentity::from_file(file.try_clone()?)?;
        ensure_path_has_identity(&lock_path, &identity, "PRL publication lock")?;
        FileExt::lock(&file).map_err(|error| {
            anyhow::anyhow!(
                "failed to lock PRL publication lock {}: {error}",
                lock_path.display(),
            )
        })?;
        ensure_path_has_identity(&lock_path, &identity, "PRL publication lock")?;
        // Keep the lock pathname between runs. Removing it would let a waiter
        // hold the old inode while a new compiler locks a newly created inode.
        Ok(Self { _file: file })
    }
}

fn output_lock_path(output: &Path) -> anyhow::Result<PathBuf> {
    let file_name = output
        .file_name()
        .ok_or_else(|| anyhow::anyhow!("output path has no file name: {}", output.display()))?;
    let mut lock_name = OsString::from(".");
    lock_name.push(file_name);
    lock_name.push(".pack.lock");
    Ok(output.with_file_name(lock_name))
}

enum OutputIdentity {
    Absent,
    Regular(FileIdentity),
}

impl OutputIdentity {
    fn capture(output: &Path) -> anyhow::Result<Self> {
        match fs::symlink_metadata(output) {
            Ok(metadata) if metadata.file_type().is_file() => {
                let identity = open_regular_path_identity(output, "existing output")?;
                Ok(Self::Regular(identity))
            }
            Ok(_) => anyhow::bail!(
                "refusing to replace non-regular output {}",
                output.display()
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::Absent),
            Err(error) => Err(anyhow::anyhow!(
                "failed to inspect existing output {}: {error}",
                output.display(),
            )),
        }
    }

    fn ensure_unchanged(&self, output: &Path) -> anyhow::Result<()> {
        match self {
            Self::Absent => match fs::symlink_metadata(output) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Ok(_) => anyhow::bail!(
                    "refusing to publish because output {} appeared during compilation",
                    output.display(),
                ),
                Err(error) => Err(anyhow::anyhow!(
                    "failed to re-inspect output {} before publication: {error}",
                    output.display(),
                )),
            },
            Self::Regular(identity) => {
                ensure_path_has_identity(output, identity, "existing output").map_err(|error| {
                    anyhow::anyhow!(
                        "refusing to publish because output {} changed during compilation: {error}",
                        output.display(),
                    )
                })
            }
        }
    }
}

fn open_regular_path_identity(path: &Path, description: &str) -> anyhow::Result<FileIdentity> {
    let before = fs::symlink_metadata(path).map_err(|error| {
        anyhow::anyhow!(
            "failed to inspect {description} {}: {error}",
            path.display()
        )
    })?;
    anyhow::ensure!(
        before.file_type().is_file(),
        "{description} {} is not a regular file",
        path.display(),
    );

    let file = File::open(path).map_err(|error| {
        anyhow::anyhow!("failed to open {description} {}: {error}", path.display())
    })?;
    anyhow::ensure!(
        file.metadata()?.file_type().is_file(),
        "{description} {} did not open as a regular file",
        path.display(),
    );
    let identity = FileIdentity::from_file(file)?;

    let after = fs::symlink_metadata(path).map_err(|error| {
        anyhow::anyhow!(
            "failed to re-inspect {description} {}: {error}",
            path.display()
        )
    })?;
    anyhow::ensure!(
        after.file_type().is_file(),
        "{description} {} changed while it was inspected",
        path.display(),
    );
    let confirmed = FileIdentity::from_path(path).map_err(|error| {
        anyhow::anyhow!(
            "failed to confirm {description} {} identity: {error}",
            path.display(),
        )
    })?;
    anyhow::ensure!(
        confirmed == identity,
        "{description} {} changed while its identity was captured",
        path.display(),
    );
    Ok(identity)
}

fn ensure_path_has_identity(
    path: &Path,
    expected: &FileIdentity,
    description: &str,
) -> anyhow::Result<()> {
    let actual = open_regular_path_identity(path, description)?;
    anyhow::ensure!(
        &actual == expected,
        "{description} {} no longer names the file owned by this invocation",
        path.display(),
    );
    Ok(())
}

/// Publish a validated staged file while excluding cooperating prl-build writers.
fn publish_validated_output(
    temporary_output: StagedPrl,
    output: &Path,
    original_output: OutputIdentity,
) -> anyhow::Result<()> {
    publish_validated_output_with_hook(temporary_output, output, original_output, || Ok(()))
}

fn publish_validated_output_with_hook(
    temporary_output: StagedPrl,
    output: &Path,
    original_output: OutputIdentity,
    after_precondition: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let _publication_lock = match OutputPublishLock::acquire(output) {
        Ok(lock) => lock,
        Err(error) => {
            return Err(failed_staging_error(
                temporary_output,
                format!("{error} after lock failure"),
            ));
        }
    };
    let temporary_path = temporary_output.path().to_path_buf();
    let precondition = temporary_output
        .ensure_path_is_owned()
        .and_then(|()| original_output.ensure_unchanged(output));
    if let Err(error) = precondition {
        return Err(failed_staging_error(
            temporary_output,
            format!("{error} after publication refusal"),
        ));
    }

    if let Err(error) = after_precondition() {
        return Err(failed_staging_error(
            temporary_output,
            format!("{error} after publication was interrupted"),
        ));
    }

    // The lock closes this window for cooperating prl-build processes. This
    // late check also catches noncooperating changes observed before rename;
    // an external writer can still race the final check and path-based rename.
    let precondition = temporary_output
        .ensure_path_is_owned()
        .and_then(|()| original_output.ensure_unchanged(output));
    if let Err(error) = precondition {
        return Err(failed_staging_error(
            temporary_output,
            format!("{error} after a late publication race"),
        ));
    }

    // `same_file::Handle` retains the existing output's OS handle. All identity
    // checks are complete, so release it before Windows replaces the destination.
    drop(original_output);

    let StagedPrl {
        temporary,
        identity,
    } = temporary_output;
    match retry_windows_publication(
        StagedPrl {
            temporary,
            identity,
        },
        cfg!(windows),
        |StagedPrl {
             temporary,
             identity,
         }| match temporary.persist(output) {
            Ok(persisted_file) => Ok((persisted_file, identity)),
            Err(tempfile::PersistError {
                error,
                file: temporary,
            }) => Err((
                StagedPrl {
                    temporary,
                    identity,
                },
                error,
            )),
        },
        std::thread::sleep,
    ) {
        Ok((persisted_file, identity)) => {
            let result = ensure_path_has_identity(output, &identity, "published output");
            drop(persisted_file);
            result
        }
        Err((staged, publish_error, retries)) => {
            let retry_context = if retries == 0 {
                String::new()
            } else {
                format!(
                    " after {retries} Windows replacement retries; close processes reading {} or check its attributes and permissions",
                    output.display(),
                )
            };
            Err(failed_staging_error(
                staged,
                format!(
                    "failed to publish temporary PRL {} to {}: {publish_error}{retry_context}",
                    temporary_path.display(),
                    output.display(),
                ),
            ))
        }
    }
}

#[cfg(test)]
#[path = "pack_output/tests.rs"]
mod tests;
