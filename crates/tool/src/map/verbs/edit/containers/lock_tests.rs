//! The locked regions through `group`, `put` and `ungroup`.
//!
//! See: context/lib/testing_guide.md

use super::super::tests::Bench;
use super::samples::{assert_notes, crate_at, group, lamp, layer, ok, refuses};
use crate::map::test_maps::{entity, map, plain, worldspawn};

/// Locked region `vault` holds a crate, a lamp and group `safe`; the crate
/// at x 512 and lamp `outside` stand clear of it.
fn vault() -> String {
    map(&[
        worldspawn(&[crate_at(0.0, 0.0), crate_at(512.0, 0.0)]),
        entity(
            1,
            &[
                ("classname", "map_region"),
                ("name", "vault"),
                ("locked", "1"),
            ],
            &[plain([-32.0; 3], [256.0; 3])],
        ),
        lamp(2, "inside", "8 8 96", &[]),
        lamp(3, "outside", "520 8 96", &[]),
        group(4, ["safe", "1", "safe-link"], &[], &[crate_at(128.0, 0.0)]),
        lamp(5, "in_safe", "136 8 96", &[("_tb_group", "1")]),
        group(6, ["far", "2", "far-link"], &[], &[crate_at(512.0, 128.0)]),
        layer(7, ["props", "3", "0"], &[]),
    ])
}

#[test]
fn container_verbs_keep_locks() {
    let into = ["--into", "layer:props"];
    let named = ["--name", "g"];
    for (verb, object, rest) in [
        ("group", "label:inside", &named[..]),
        ("group", "brush[0,0,0..64,64,64]", &named),
        ("group", "group:safe", &named),
        ("put", "label:inside", &into),
        ("put", "label:in_safe", &into),
        ("put", "group:safe", &into),
        ("ungroup", "group:safe", &[]),
    ] {
        let bench = Bench::new(&vault());
        let before = bench.text();
        let args = [&[object], rest].concat();
        let says = ["locked region `vault`", "--force-lock"];
        refuses(&bench, verb, &args, &says);
        let forced = [&args[..], &["--force-lock", "--json"]].concat();
        let output = bench.run(verb, &forced);
        ok(&output);
        assert_notes(&output, &["changed inside locked region `vault`"]);
        assert_ne!(bench.text(), before, "{verb} {object}");
    }
    // Nothing outside the region is held back.
    let bench = Bench::new(&vault());
    ok(&bench.run("group", &["label:outside", "--name", "g"]));
    ok(&bench.run("put", &["label:outside", "--into", "layer:props"]));
    ok(&bench.run("ungroup", &["group:far"]));

    // The region's own entity and brush refuse either way, alone and in a
    // group.
    let bench = Bench::new(&vault());
    for own in ["region:vault", "brush[-32,-32,-32..256,256,256]"] {
        let says = ["belongs to locked region `vault`", "only the author can"];
        let grouped = [own, "--name", "g", "--force-lock"];
        refuses(&bench, "group", &grouped[..3], &says);
        refuses(&bench, "group", &grouped, &says);
        let put = [own, "--into", "layer:props", "--force-lock"];
        refuses(&bench, "put", &put[..3], &says);
        refuses(&bench, "put", &put, &says);
    }
    let held = vault().replace("\"locked\" \"1\"", "\"locked\" \"1\"\n\"_tb_group\" \"1\"");
    let bench = Bench::new(&held);
    let says = ["belongs to locked region `vault`"];
    refuses(&bench, "ungroup", &["group:safe", "--force-lock"], &says);
}
