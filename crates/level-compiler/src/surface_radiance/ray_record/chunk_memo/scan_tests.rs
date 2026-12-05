// Source gates (S8): a ray-chunk memo entry holds summed outputs only, no PRL writer or cache
// module reads the memo, and nothing it stores names a light, a record, a hit or a digest.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · context/lib/testing_guide.md §3

use std::path::{Path, PathBuf};

fn compiler_src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn read(path: &str) -> String {
    std::fs::read_to_string(compiler_src().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// `source` with `//` comments removed.
fn code(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The body of the first `struct` or `enum` named `name` in `code`,
/// whitespace collapsed.
fn body(code: &str, keyword: &str, name: &str) -> String {
    let header = format!("{keyword} {name} ");
    let at = code
        .find(&header)
        .unwrap_or_else(|| panic!("no {keyword} {name}"));
    let open = at + code[at..].find('{').expect("a body");
    let mut depth = 0;
    let mut close = open;
    for (offset, c) in code[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = open + offset;
                    break;
                }
            }
            _ => {}
        }
    }
    code[open + 1..close]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// What an entry stores, by type: per probe its coefficients and depth
// moments and its depth-tile candidate (score and tile), per patch a value.
// No light, record, hit, triangle or digest is named in the entry codec.
#[test]
fn a_chunk_entry_holds_only_summed_outputs() {
    let entry = code(&read("surface_radiance/ray_record/chunk_memo/entry.rs"));
    assert_eq!(
        body(&entry, "struct", "StoredMoments"),
        "pub(crate) coefficients: [f32; 27], pub(crate) mean_distance: u16, \
         pub(crate) mean_sq_distance: u16,"
    );
    assert_eq!(
        body(&entry, "enum", "StoredProbe"),
        "Invalid, Valid { probe: StoredMoments, candidate: Option<Box<DepthCandidate>>, },"
    );
    let tiles = code(&read("sh_bake/depth_tiles.rs"));
    assert_eq!(
        body(&tiles, "struct", "DepthCandidate"),
        "pub(crate) score: f32, pub(crate) tile: [[u16; 2]; PROBE_DEPTH_TILE_TEXELS],"
    );
    let patch = &entry[entry.find("fn encode_patch").expect("encode_patch")..];
    let patch = &patch[..patch.find("\n}\n").expect("its end")];
    assert!(
        patch.contains("values: &[[f32; 3]]"),
        "a patch entry is one value per patch"
    );
    for forbidden in [
        "light",
        "Light",
        "record",
        "Record",
        "Hit",
        "triangle",
        "digest",
        "Digest",
        "blake3",
        "hash",
        "[u8; 32]",
        "Serialize",
        "postcard",
    ] {
        assert!(
            !entry.contains(forbidden),
            "the entry codec names `{forbidden}`"
        );
    }
}

// The call needles are spelled in two pieces: the compiler's persistence
// source gate, `tests/coloured_bounce_source_gates.rs`, scans this file's
// text for cache-write calls and would parse a whole needle as one.
const MEMO_PUT: &str = concat!("memo.put", "(");
const PUT: &str = concat!(".put", "(");

// Every memo entry the passes file is an encoded payload of values: each
// `memo.put` passes `encode_patch` or `encode_brick` output, and the memo's
// one cache write stores the payload it is handed under the key.
#[test]
fn every_memo_write_files_an_encoded_payload_of_values() {
    let mut puts = 0;
    for path in [
        "surface_radiance/bounce/recorded.rs",
        "surface_radiance/ray_record/probe_gather.rs",
    ] {
        for line in code(&read(path)).lines() {
            if line.contains(MEMO_PUT) {
                puts += 1;
                assert!(
                    line.contains("&encode_patch(") || line.contains("&encode_brick("),
                    "{path} files something other than an encoded payload: {}",
                    line.trim()
                );
            }
        }
    }
    assert_eq!(puts, 2, "one write per pass kind");
    let memo = code(&read("surface_radiance/ray_record/chunk_memo.rs"));
    let writes: Vec<&str> = memo
        .lines()
        .filter(|line| line.contains(PUT) || line.contains(".put_"))
        .collect();
    assert_eq!(
        writes,
        ["        self.cache.put(&chunk_memo_key(input), payload);"],
        "the memo's one cache write"
    );
    assert!(memo.contains("pub(crate) fn put(&self, input: &[u8; 32], payload: &[u8])"));
}

/// Every non-test `.rs` file under `dir`, its path relative to `root`
/// joined by `/` (testing_guide.md §Source-scanning tests).
fn sources(root: &Path, dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).expect("source dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(root, &path, prefix, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let relative: Vec<String> = path
                .strip_prefix(root)
                .expect("under root")
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            let name = format!("{prefix}/{}", relative.join("/"));
            if name.ends_with("tests.rs") || name.ends_with("test_fixtures.rs") {
                continue;
            }
            out.push((name, std::fs::read_to_string(&path).expect("readable")));
        }
    }
}

/// Every identifier in `code`, string-literal contents included.
fn identifiers(code: &str) -> std::collections::BTreeSet<&str> {
    code.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .collect()
}

// No PRL writer and no cache module names the memo, its keys or its
// payloads; they are named, as whole identifiers, only by the SH base
// stage's ray records, the later bounces and the gather.
#[test]
fn no_prl_writer_or_cache_module_reads_the_chunk_memo() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let compiler = crates.join("level-compiler").join("src");
    let format = crates.join("level-format").join("src");
    let mut files = Vec::new();
    sources(&compiler, &compiler, "level-compiler", &mut files);
    sources(&format, &format, "level-format", &mut files);
    let symbols = [
        "ChunkMemo",
        "ChunkMemoReport",
        "BucketKey",
        "BucketKeys",
        "ChunkKeyBase",
        "FaceSources",
        "StoredProbe",
        "StoredMoments",
        "encode_patch",
        "encode_brick",
        "decode_patch",
        "decode_brick",
        "SH_RAY_CHUNK_STAGE_ID",
        "sh_ray_chunk",
    ];
    let writes_prl = |name: &str| {
        name.starts_with("level-format/")
            || name.starts_with("level-compiler/pack")
            || name == "level-compiler/pipeline/finalized_publication.rs"
    };
    let readers = [
        "level-compiler/surface_radiance.rs",
        "level-compiler/surface_radiance/bounce.rs",
        "level-compiler/surface_radiance/bounce/recorded.rs",
        "level-compiler/surface_radiance/ray_record.rs",
        "level-compiler/surface_radiance/ray_record/chunk_memo.rs",
        "level-compiler/surface_radiance/ray_record/chunk_memo/entry.rs",
        "level-compiler/surface_radiance/ray_record/chunk_memo/key.rs",
        "level-compiler/surface_radiance/ray_record/locality.rs",
        "level-compiler/surface_radiance/ray_record/price.rs",
        "level-compiler/surface_radiance/ray_record/probe_gather.rs",
        "level-compiler/surface_radiance/ray_record/session.rs",
    ];
    let mut writers = 0;
    for (name, source) in &files {
        let code = code(source);
        let words = identifiers(&code);
        let names: Vec<&str> = symbols
            .iter()
            .copied()
            .filter(|symbol| words.contains(symbol))
            .collect();
        if writes_prl(name) {
            writers += 1;
        }
        if names.is_empty() {
            continue;
        }
        assert!(!writes_prl(name), "{name}, a PRL writer, names {names:?}");
        assert!(
            !name.starts_with("level-compiler/cache"),
            "{name}, in the cache, names {names:?}"
        );
        assert!(
            readers.contains(&name.as_str()),
            "{name} names the ray-chunk memo ({names:?}) outside the SH base's records"
        );
    }
    assert!(writers > 10, "the PRL writers were found: {writers}");
}

// No per-light value reaches the memo: its key, payload and driver code
// name no light. The key reads summed source digests per face, never a
// layer.
#[test]
fn the_chunk_memo_names_no_light() {
    for path in [
        "surface_radiance/ray_record/chunk_memo.rs",
        "surface_radiance/ray_record/chunk_memo/entry.rs",
        "surface_radiance/ray_record/chunk_memo/key.rs",
    ] {
        let code = code(&read(path)).to_lowercase();
        for forbidden in ["light", "layer"] {
            assert!(!code.contains(forbidden), "{path} names `{forbidden}`");
        }
    }
}
