use super::*;

fn staging_artifacts(output: &Path) -> Vec<PathBuf> {
    let parent = output.parent().expect("test output has a parent");
    let prefix = format!(
        ".{}.pack-",
        output
            .file_name()
            .expect("test output has a file name")
            .to_string_lossy()
    );
    std::fs::read_dir(parent)
        .expect("test output parent should be readable")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
        })
        .collect()
}

/// A publication-output path under the system temp directory, unique per
/// process and per test thread.
///
/// The thread name is sanitized rather than interpolated raw. `cargo test`
/// names each thread after the test path it runs (`pack::pack_output::tests::…`),
/// and `::` is not legal in a Windows filename — so building a path from the
/// raw name failed there with os error 123, for every test that used one.
/// Every character that is not portable in a path component is replaced, not
/// `::` specifically, so a test added later cannot reintroduce the bug with a
/// differently illegal name.
///
/// The name is kept rather than swapped for a counter because these land in
/// a directory shared with the rest of the system: it is what identifies
/// which test left one behind. Pass an empty `extension` for a path the test
/// creates as a directory.
fn temp_output_path(stem: &str, extension: &str) -> PathBuf {
    let thread = std::thread::current();
    let sanitized: String = thread
        .name()
        .unwrap_or("test")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();

    let mut name = format!("postretro-{stem}-{}-{sanitized}", std::process::id());
    if !extension.is_empty() {
        name.push('.');
        name.push_str(extension);
    }
    std::env::temp_dir().join(name)
}

fn remove_publication_test_artifacts(output: &Path) {
    for path in staging_artifacts(output) {
        std::fs::remove_file(path).expect("publish artifact should be removable");
    }
    let lock_path = output_lock_path(output).expect("test output should have a lock path");
    if lock_path.exists() {
        std::fs::remove_file(lock_path).expect("publication lock should be removable");
    }
}

fn assert_failed_one_shot_writer_preserves_output_and_cleans_staging(
    case: &str,
    declared_byte_len: u64,
    write: impl FnOnce(&mut dyn Write) -> anyhow::Result<()>,
    expected_error: &str,
) {
    let output = temp_output_path(&format!("one-shot-section-{case}"), "prl");
    let previous_bytes = b"previous valid PRL";
    std::fs::write(&output, previous_bytes).expect("should create previous output");

    let error = write_and_validate_sections(
        &output,
        vec![PlannedSection::with_writer(
            SectionId::Geometry as u32,
            1,
            declared_byte_len,
            write,
        )],
    )
    .expect_err("a failing one-shot writer must not publish its staging file");

    assert!(
        error.to_string().contains(expected_error),
        "unexpected one-shot writer error: {error:#}"
    );
    assert_eq!(
        std::fs::read(&output).expect("previous output must remain readable"),
        previous_bytes,
        "a failed one-shot writer must not replace the previous output"
    );
    assert!(
        staging_artifacts(&output).is_empty(),
        "failed one-shot staging should be cleaned up"
    );
    std::fs::remove_file(&output).expect("output should be removable");
    remove_publication_test_artifacts(&output);
}

#[test]
fn section_footprint_names_known_ids_and_retains_unknown_ids() {
    let footprint = report_section_footprint(
        &[
            SectionDescriptor {
                section_id: SectionId::Geometry as u32,
                version: 1,
                byte_len: 3,
            },
            SectionDescriptor {
                section_id: 9_001,
                version: 1,
                byte_len: 5,
            },
        ],
        Default::default(),
    );

    assert_eq!(footprint.payload_bytes, 8);
    assert_eq!(
        footprint.sections,
        vec![
            SectionFootprint {
                section_id: SectionId::Geometry as u32,
                section_name: Some(SectionId::Geometry),
                payload_bytes: 3,
            },
            SectionFootprint {
                section_id: 9_001,
                section_name: None,
                payload_bytes: 5,
            },
        ]
    );
}

#[test]
fn section_footprint_includes_optional_sections_only_when_emitted_and_sums_them_by_id() {
    let required = SectionDescriptor {
        section_id: SectionId::Geometry as u32,
        version: 1,
        byte_len: 3,
    };
    let optional = SectionDescriptor {
        section_id: SectionId::Lightmap as u32,
        version: 1,
        byte_len: 5,
    };

    let without_optional =
        report_section_footprint(std::slice::from_ref(&required), Default::default());
    let with_optional = report_section_footprint(&[required, optional], Default::default());

    assert_eq!(without_optional.payload_bytes, 3);
    assert_eq!(
        without_optional
            .sections
            .iter()
            .map(|section| section.section_id)
            .collect::<Vec<_>>(),
        vec![SectionId::Geometry as u32]
    );
    assert_eq!(with_optional.payload_bytes, 8);
    assert_eq!(
        with_optional
            .sections
            .iter()
            .map(|section| section.section_id)
            .collect::<Vec<_>>(),
        vec![SectionId::Geometry as u32, SectionId::Lightmap as u32]
    );
    let family = [SectionId::Lightmap, SectionId::ShadowmaskAtlas];
    assert_eq!(without_optional.payload_bytes_of(&family), 0);
    assert_eq!(with_optional.payload_bytes_of(&family), 5);
}

#[test]
fn windows_publication_retry_retries_transient_replacement_errors() {
    let mut attempts = 0;
    let mut delays = Vec::new();
    let result: std::result::Result<(), ((), std::io::Error, u32)> = retry_windows_publication(
        (),
        true,
        |_| {
            attempts += 1;
            if attempts <= 2 {
                Err((
                    (),
                    std::io::Error::from_raw_os_error(WINDOWS_ERROR_ACCESS_DENIED),
                ))
            } else {
                Ok(())
            }
        },
        |delay| delays.push(delay),
    );

    result.expect("transient Windows replacement failures should retry");
    assert_eq!(attempts, 3);
    assert_eq!(
        delays,
        vec![
            WINDOWS_PUBLISH_RETRY_BASE_DELAY,
            WINDOWS_PUBLISH_RETRY_BASE_DELAY * 2,
        ]
    );
}

#[test]
fn non_windows_publication_retry_returns_first_replace_failure() {
    let mut attempts = 0;
    let result: std::result::Result<(), ((), std::io::Error, u32)> = retry_windows_publication(
        (),
        false,
        |_| {
            attempts += 1;
            Err((
                (),
                std::io::Error::from_raw_os_error(WINDOWS_ERROR_ACCESS_DENIED),
            ))
        },
        |_| panic!("non-Windows publication must not sleep and retry"),
    );

    let (_, error, retries) = result.expect_err("non-Windows failure should return directly");
    assert_eq!(attempts, 1);
    assert_eq!(error.raw_os_error(), Some(WINDOWS_ERROR_ACCESS_DENIED));
    assert_eq!(retries, 0);
}

#[test]
fn streamed_write_matches_legacy_container_bytes_and_file_readback() {
    let output = temp_output_path("streamed-pack", "prl");
    let lightmap = postretro_level_format::lightmap::LightmapSection::empty(2);
    let legacy_sections = vec![
        postretro_level_format::SectionBlob {
            section_id: SectionId::Geometry as u32,
            version: 1,
            data: vec![0x01, 0x02, 0x03],
        },
        postretro_level_format::SectionBlob {
            section_id: SectionId::Lightmap as u32,
            version: 1,
            data: lightmap.to_bytes(),
        },
    ];
    let mut expected = Vec::new();
    postretro_level_format::write_prl(&mut expected, &legacy_sections)
        .expect("legacy PRL should serialize");

    write_and_validate_sections(
        &output,
        vec![
            PlannedSection::new(SectionId::Geometry as u32, 1, 3, || {
                Ok(vec![0x01, 0x02, 0x03])
            }),
            PlannedSection::with_writer(
                SectionId::Lightmap as u32,
                1,
                lightmap.byte_len() as u64,
                |writer| Ok(lightmap.write_to(writer)?),
            ),
        ],
    )
    .expect("streamed PRL should write and read back");

    assert_eq!(
        std::fs::read(&output).expect("streamed output should exist"),
        expected
    );
    std::fs::remove_file(&output).expect("output should be removable");
    remove_publication_test_artifacts(&output);
}

#[test]
fn one_shot_section_writer_streams_chunks_without_a_payload_vec() {
    let output = temp_output_path("one-shot-section-writer", "prl");

    write_and_validate_sections(
        &output,
        vec![PlannedSection::with_writer(
            SectionId::Geometry as u32,
            1,
            5,
            |writer| {
                writer.write_all(&[0x01, 0x02])?;
                writer.write_all(&[0x03, 0x04, 0x05])?;
                Ok(())
            },
        )],
    )
    .expect("a chunked one-shot writer should produce a valid PRL");

    let mut file = File::open(&output).expect("streamed output should exist");
    let container = postretro_level_format::read_container(&mut file)
        .expect("written PRL should have a readable container");
    assert_eq!(
        postretro_level_format::read_section_data(
            &mut file,
            &container,
            SectionId::Geometry as u32,
        )
        .expect("section read should succeed"),
        Some(vec![0x01, 0x02, 0x03, 0x04, 0x05])
    );

    std::fs::remove_file(&output).expect("output should be removable");
    remove_publication_test_artifacts(&output);
}

#[test]
fn one_shot_section_writer_partial_error_preserves_output_and_cleans_staging() {
    assert_failed_one_shot_writer_preserves_output_and_cleans_staging(
        "partial-error",
        3,
        |writer| {
            writer.write_all(&[0x01])?;
            anyhow::bail!("test one-shot writer stopped after a partial payload")
        },
        "test one-shot writer stopped after a partial payload",
    );
}

#[test]
fn one_shot_section_writer_short_write_preserves_output_and_cleans_staging() {
    assert_failed_one_shot_writer_preserves_output_and_cleans_staging(
        "short-write",
        3,
        |writer| {
            writer.write_all(&[0x01, 0x02])?;
            Ok(())
        },
        "section Geometry (id 17) wrote 2 bytes but its table declares 3",
    );
}

#[test]
fn one_shot_section_writer_long_write_preserves_output_and_cleans_staging() {
    assert_failed_one_shot_writer_preserves_output_and_cleans_staging(
        "long-write",
        3,
        |writer| {
            writer.write_all(&[0x01, 0x02, 0x03, 0x04])?;
            Ok(())
        },
        "section Geometry (id 17) wrote 4 bytes but its table declares 3",
    );
}

#[test]
fn section_footprint_matches_flushed_container_payload_portion() {
    let output = temp_output_path("section-footprint", "prl");
    let sections = vec![
        PlannedSection::new(SectionId::Geometry as u32, 1, 3, || Ok(vec![1, 2, 3])),
        PlannedSection::new(9_001, 1, 5, || Ok(vec![4, 5, 6, 7, 8])),
    ];
    let descriptors: Vec<_> = sections
        .iter()
        .map(|section| section.descriptor.clone())
        .collect();
    let footprint = report_section_footprint(&descriptors, Default::default());

    write_and_validate_sections(&output, sections)
        .expect("streamed PRL should write and read back");

    let file_bytes = std::fs::metadata(&output)
        .expect("streamed output should exist")
        .len();
    let header_and_table_bytes = 8 + footprint.sections.len() as u64 * 22;
    assert_eq!(
        file_bytes - header_and_table_bytes,
        footprint.payload_bytes,
        "the report excludes only the PRL header and section table"
    );

    std::fs::remove_file(&output).expect("output should be removable");
    remove_publication_test_artifacts(&output);
}

#[test]
fn streamed_write_rejects_declared_payload_length_mismatch() {
    let output = temp_output_path("streamed-pack-mismatch", "prl");
    let error = write_and_validate_sections(
        &output,
        vec![PlannedSection::new(
            SectionId::Geometry as u32,
            1,
            3,
            || Ok(vec![0x01, 0x02]),
        )],
    )
    .expect_err("writer must reject a declared length mismatch");

    assert!(
        error
            .to_string()
            .contains("section Geometry (id 17) wrote 2 bytes but its table declares 3")
    );
    assert!(
        !output.exists(),
        "a declared-length mismatch must not leave a malformed final PRL"
    );
    remove_publication_test_artifacts(&output);
}

#[test]
fn streamed_write_replaces_existing_output_without_staging_artifacts() {
    let output = temp_output_path("streamed-pack-replace", "prl");
    std::fs::write(&output, b"previous valid PRL").expect("should create previous output");

    write_and_validate_sections(
        &output,
        vec![PlannedSection::new(
            SectionId::Geometry as u32,
            1,
            3,
            || Ok(vec![0x01, 0x02, 0x03]),
        )],
    )
    .expect("streamed PRL should replace the previous output");

    assert_ne!(
        std::fs::read(&output).expect("replacement output must exist"),
        b"previous valid PRL"
    );
    assert!(
        staging_artifacts(&output).is_empty(),
        "a successful publish must not leave temporary or backup files"
    );
    assert!(
        output_lock_path(&output)
            .expect("test output should have a lock path")
            .is_file(),
        "the stable lock inode must remain for later compiler invocations"
    );
    std::fs::remove_file(&output).expect("output should be removable");
    remove_publication_test_artifacts(&output);
}

#[test]
fn streamed_write_failure_preserves_existing_output_and_cleans_staging() {
    let output = temp_output_path("streamed-pack-preserve", "prl");
    let previous_bytes = b"previous valid PRL";
    std::fs::write(&output, previous_bytes).expect("should create previous output");

    let error = write_and_validate_sections(
        &output,
        vec![PlannedSection::new(
            SectionId::Geometry as u32,
            1,
            3,
            || Ok(vec![0x01, 0x02]),
        )],
    )
    .expect_err("writer must reject a declared length mismatch");

    assert!(
        error
            .to_string()
            .contains("wrote 2 bytes but its table declares 3")
    );
    assert_eq!(
        std::fs::read(&output).expect("previous output must remain readable"),
        previous_bytes,
        "a write failure must not replace the previous output"
    );
    assert!(
        staging_artifacts(&output).is_empty(),
        "failed staging should be cleaned up"
    );
    std::fs::remove_file(&output).expect("output should be removable");
    remove_publication_test_artifacts(&output);
}

// Regression: failed compilation replaced a directory at the requested output path.
#[test]
fn streamed_write_rejects_directory_output_before_staging() {
    let output = temp_output_path("streamed-pack-directory", "");
    std::fs::create_dir(&output).expect("should create directory output fixture");

    let error = write_and_validate_sections(
        &output,
        vec![PlannedSection::new(
            SectionId::Geometry as u32,
            1,
            1,
            || panic!("non-regular output must be rejected before encoding"),
        )],
    )
    .expect_err("a directory cannot be replaced with a PRL");

    assert!(error.to_string().contains("non-regular output"));
    assert!(output.is_dir(), "the existing directory must remain intact");
    assert!(
        staging_artifacts(&output).is_empty(),
        "rejection before staging must not create a temporary file"
    );
    std::fs::remove_dir(output).expect("directory fixture should be removable");
}

// Regression: cleanup must not unlink a replacement installed before its identity check.
#[test]
fn failed_staging_cleanup_preserves_replacement_swapped_before_identity_check() {
    let output = temp_output_path("streamed-pack-cleanup-identity", "prl");
    let file_name = output.file_name().expect("test output has a file name");
    let staged = StagedPrl::create(&output, file_name).expect("staging should succeed");
    let staged_path = staged.path().to_path_buf();
    let displaced = output.with_extension("owned-staging");
    staged
        .ensure_path_is_owned()
        .expect("the pre-cleanup identity check should pass");
    std::fs::rename(&staged_path, &displaced).expect("should displace owned staging file");
    std::fs::write(&staged_path, b"later replacement")
        .expect("should install replacement at staging path");

    let error = staged
        .discard()
        .expect_err("cleanup must reject a replacement staging path");

    assert!(error.to_string().contains("no longer names the file owned"));
    assert_eq!(
        std::fs::read(&staged_path).expect("replacement must remain readable"),
        b"later replacement"
    );
    std::fs::remove_file(staged_path).expect("replacement should be removable");
    std::fs::remove_file(displaced).expect("owned staging file should be removable");
}

// Regression: read-back reopened a replaced staging pathname and could publish its valid bytes.
#[test]
fn staged_readback_and_publish_remain_bound_to_original_file() {
    let output = temp_output_path("streamed-pack-staged-identity", "prl");
    let file_name = output.file_name().expect("test output has a file name");
    let original_output = OutputIdentity::capture(&output).expect("output should be absent");
    let mut staged = StagedPrl::create(&output, file_name).expect("staging should succeed");
    let descriptor = SectionDescriptor {
        section_id: SectionId::Geometry as u32,
        version: 1,
        byte_len: 3,
    };
    write_prl_header_and_table(staged.file_mut(), std::slice::from_ref(&descriptor))
        .expect("header should write");
    staged
        .file_mut()
        .write_all(&[1, 2, 3])
        .expect("payload should write");
    staged.file_mut().flush().expect("staging should flush");

    let staged_path = staged.path().to_path_buf();
    let displaced = output.with_extension("owned-staging");
    std::fs::rename(&staged_path, &displaced).expect("should displace owned staging file");
    let mut replacement = Vec::new();
    postretro_level_format::write_prl(
        &mut replacement,
        &[postretro_level_format::SectionBlob {
            section_id: SectionId::Geometry as u32,
            version: 1,
            data: vec![9, 9, 9],
        }],
    )
    .expect("replacement PRL should encode");
    std::fs::write(&staged_path, replacement).expect("replacement PRL should write");

    validate_readback(staged.file_mut(), std::slice::from_ref(&descriptor), None)
        .expect("read-back should validate the original open file");
    let error = publish_validated_output(staged, &output, original_output)
        .expect_err("publication must reject the replacement staging identity");

    assert!(error.to_string().contains("no longer names the file owned"));
    assert!(!output.exists(), "replacement bytes must not be published");
    assert!(
        staged_path.exists(),
        "replacement staging file must not be deleted"
    );
    std::fs::remove_file(staged_path).expect("replacement staging should be removable");
    std::fs::remove_file(displaced).expect("owned staging file should be removable");
    remove_publication_test_artifacts(&output);
}

// Regression: symlink outputs previously changed target semantics during publication.
#[cfg(unix)]
#[test]
fn streamed_write_rejects_symlink_output_before_staging() {
    use std::os::unix::fs::symlink;

    let output = temp_output_path("streamed-pack-symlink", "prl");
    let target = output.with_extension("target");
    std::fs::write(&target, b"symlink target").expect("should create symlink target");
    symlink(&target, &output).expect("should create output symlink");

    let error = write_and_validate_sections(
        &output,
        vec![PlannedSection::new(
            SectionId::Geometry as u32,
            1,
            1,
            || panic!("symlink output must be rejected before encoding"),
        )],
    )
    .expect_err("a symlink cannot be replaced with a PRL");

    assert!(error.to_string().contains("non-regular output"));
    assert!(
        std::fs::symlink_metadata(&output)
            .expect("output symlink should remain")
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read(&target).expect("symlink target should remain readable"),
        b"symlink target"
    );
    assert!(staging_artifacts(&output).is_empty());
    std::fs::remove_file(output).expect("output symlink should be removable");
    std::fs::remove_file(target).expect("symlink target should be removable");
}

// Regression: Windows backup publication could strand the original after an output race.
#[test]
fn publication_rejects_nonregular_output_replacement_without_moving_original() {
    let output = temp_output_path("streamed-pack-output-race", "prl");
    let original = output.with_extension("original");
    let previous_bytes = b"previous valid PRL";
    std::fs::write(&output, previous_bytes).expect("should create previous output");
    let original_output = OutputIdentity::capture(&output).expect("output should be regular");
    let file_name = output.file_name().expect("test output has a file name");
    let mut staged = StagedPrl::create(&output, file_name).expect("staging should succeed");
    staged
        .file_mut()
        .write_all(b"validated replacement")
        .expect("staging should write");
    staged.file_mut().flush().expect("staging should flush");
    std::fs::rename(&output, &original).expect("should preserve original fixture");
    std::fs::create_dir(&output).expect("should install raced directory output");

    let error = publish_validated_output(staged, &output, original_output)
        .expect_err("publishing over a raced directory must fail");

    assert!(error.to_string().contains("changed during compilation"));
    assert!(output.is_dir(), "raced directory must remain intact");
    assert_eq!(
        std::fs::read(&original).expect("original output must remain readable"),
        previous_bytes
    );
    assert!(staging_artifacts(&output).is_empty());
    std::fs::remove_dir(&output).expect("raced directory should be removable");
    std::fs::remove_file(original).expect("original fixture should be removable");
    remove_publication_test_artifacts(&output);
}

// Regression: publication overwrote an output installed after its precondition check.
#[test]
fn publication_rejects_regular_output_replaced_after_precondition() {
    let output = temp_output_path("streamed-pack-regular-race", "prl");
    let original = output.with_extension("original");
    std::fs::write(&output, b"original output").expect("should create original output");
    let original_output = OutputIdentity::capture(&output).expect("output should be regular");
    let file_name = output.file_name().expect("test output has a file name");
    let mut staged = StagedPrl::create(&output, file_name).expect("staging should succeed");
    staged
        .file_mut()
        .write_all(b"validated replacement")
        .expect("staging should write");
    staged.file_mut().flush().expect("staging should flush");
    let error = publish_validated_output_with_hook(staged, &output, original_output, || {
        let lock_path = output_lock_path(&output)?;
        let competing_lock = OpenOptions::new().read(true).write(true).open(lock_path)?;
        assert!(matches!(
            FileExt::try_lock(&competing_lock),
            Err(fs4::TryLockError::WouldBlock)
        ));
        // Model an external writer that ignores the compiler's advisory lock.
        std::fs::rename(&output, &original).expect("should preserve original fixture");
        std::fs::write(&output, b"concurrent writer").expect("should install raced output");
        Ok(())
    })
    .expect_err("publishing over a raced regular file must fail");

    assert!(error.to_string().contains("changed during compilation"));
    assert_eq!(
        std::fs::read(&output).expect("concurrent output must remain readable"),
        b"concurrent writer"
    );
    assert_eq!(
        std::fs::read(&original).expect("original output must remain readable"),
        b"original output"
    );
    assert!(staging_artifacts(&output).is_empty());
    std::fs::remove_file(&output).expect("concurrent output should be removable");
    std::fs::remove_file(original).expect("original fixture should be removable");
    remove_publication_test_artifacts(&output);
}
