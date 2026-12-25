//! SeamWindows (id 63) through `prl-build`: written for a seamless seam alone,
//! loaded back, and changing no other section.
//! See: context/lib/build_pipeline.md §PRL section IDs (SeamWindows, id 63)

mod prl_build_support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Output;

use postretro_level_format::{SectionId, read_container, read_section_data};

use prl_build_support::prl_build;

/// The dev seam pair's first map, whose one seam is classic.
fn classic_map() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/maps/seam-pair-a.map");
    std::fs::read_to_string(path).expect("read seam-pair-a.map")
}

fn seamless_map() -> String {
    let name = "\"name\" \"pair_door\"\n";
    let classic = classic_map();
    assert_eq!(classic.matches(name).count(), 1, "one seam");
    classic.replace(name, &format!("{name}\"mode\" \"seamless\"\n"))
}

/// `map` with a prefetch region naming `seam`, over the seam's own brush.
fn with_prefetch(map: &str, seam: &str) -> String {
    let entity = map
        .find("\"classname\" \"level_seam\"")
        .expect("a level_seam");
    let brush = &map[entity..];
    let open = brush.find("\n{\n").expect("a brush opens");
    let close = brush[open..].find("\n}\n").expect("a brush closes");
    let brush = &brush[open..open + close + 2];
    format!(
        "{}\n{{\n\"classname\" \"level_seam_prefetch\"\n\"seam\" \"{seam}\"{brush}\n}}\n",
        map.trim_end()
    )
}

fn build(out: &Path, name: &str, map_text: &str) -> (PathBuf, Output) {
    let map = out.join(format!("{name}.map"));
    std::fs::write(&map, map_text).expect("write map");
    let prl = out.join(format!("{name}.prl"));
    let output = prl_build()
        .arg(&map)
        .arg("-o")
        .arg(&prl)
        .arg("--no-tui")
        .arg("--no-cache")
        .arg("--baked-root")
        .arg(out.join("baked"))
        .output()
        .expect("spawn prl-build");
    (prl, output)
}

fn compile(out: &Path, name: &str, map_text: &str) -> PathBuf {
    let (prl, output) = build(out, name, map_text);
    assert!(
        output.status.success(),
        "`{name}` failed to compile\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    prl
}

/// Every section's bytes by id.
fn sections(prl: &Path) -> BTreeMap<u32, Vec<u8>> {
    let mut cursor = std::io::Cursor::new(std::fs::read(prl).expect("read PRL"));
    let metadata = read_container(&mut cursor).expect("container");
    let ids: Vec<u32> = metadata
        .sections
        .iter()
        .map(|entry| entry.section_id)
        .collect();
    ids.into_iter()
        .map(|id| {
            let data = read_section_data(&mut cursor, &metadata, id)
                .expect("read section")
                .expect("the table names it");
            (id, data)
        })
        .collect()
}

#[test]
fn only_a_seamless_seam_writes_seam_windows_and_it_changes_no_other_section() {
    let out = tempfile::tempdir().expect("temp output directory");
    let classic = compile(out.path(), "classic", &classic_map());
    let seamless = compile(out.path(), "seamless", &seamless_map());

    let world = postretro_level_loader::load_prl(seamless.to_str().unwrap()).unwrap();
    let windows = world.seam_windows.as_ref().expect("a seamless seam");
    let record = windows.record_for(0).expect("the one seam's record");
    assert!(!record.seam_cells.is_empty(), "the doorway is open space");
    assert!(!record.sh_bound.is_empty(), "the map streams SH");
    assert!(record.lightmap_layers.lightmap > 0, "and a lightmap");

    let mut seamless = sections(&seamless);
    let mut classic = sections(&classic);
    assert!(seamless.remove(&(SectionId::SeamWindows as u32)).is_some());
    // The seam's mode sits in its own record and its map-entity companion.
    for section in [SectionId::Seams, SectionId::MapEntity] {
        let id = section as u32;
        assert_ne!(seamless.remove(&id), classic.remove(&id), "{section:?}");
    }
    assert!(
        !classic.contains_key(&(SectionId::SeamWindows as u32)),
        "a map of classic seams packs no windows"
    );
    assert!(
        seamless.keys().eq(classic.keys()),
        "{:?} vs {:?}",
        seamless.keys(),
        classic.keys()
    );
    for (id, bytes) in &classic {
        assert!(seamless[id] == *bytes, "section {id} differs");
    }
}

#[test]
fn an_authored_region_for_the_seam_compiles_and_one_for_no_seam_fails_the_build() {
    let out = tempfile::tempdir().expect("temp output directory");
    let map = seamless_map();
    let prl = compile(out.path(), "authored", &with_prefetch(&map, "pair_door"));
    let world = postretro_level_loader::load_prl(prl.to_str().unwrap()).unwrap();
    let windows = world.seam_windows.as_ref().expect("a seamless seam");
    let record = windows.record_for(0).expect("the one seam's record");
    assert_eq!(
        record.region_cells, record.seam_cells,
        "the region is the seam's own brush"
    );

    let (_, output) = build(out.path(), "unknown", &with_prefetch(&map, "pair_dor"));
    assert!(!output.status.success(), "an unknown seam fails the build");
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text);
    assert!(text.contains("unknown seam `pair_dor`"), "{text}");
}
