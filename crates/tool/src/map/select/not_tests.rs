//! `not:`: what it leaves out, what it is not, and when its filter names
//! nothing.
//!
//! See: context/lib/testing_guide.md

use super::bound::Fault;
use super::term::{check, words};
use super::tests::{found, group, light, run};
use crate::map::index::Index;
use crate::map::index::descriptor::Malformed;
use crate::map::test_maps::{entity, map, parse, plain, worldspawn};

/// Region `hall` over x 0..100; a brush and a light in it, a brush and a
/// light outside, and group `booth` outside, holding a light; `empty` holds
/// nothing.
fn hall() -> String {
    map(&[
        worldspawn(&[plain([8.0; 3], [16.0; 3]), plain([200.0; 3], [208.0; 3])]),
        entity(
            1,
            &[("classname", "map_region"), ("name", "hall")],
            &[plain([0.0; 3], [100.0; 3])],
        ),
        light(2, "50 50 50", &[("label", "inside"), ("light", "300")]),
        light(3, "300 0 0", &[("label", "outside")]),
        group(4, "9", "booth", &[], &[]),
        light(5, "400 0 0", &[("label", "held"), ("_tb_group", "9")]),
        group(6, "10", "empty", &[], &[]),
    ])
}

/// What is wrong with `typed`, which must be malformed.
fn malformed(index: &Index<'_>, typed: &[&str]) -> String {
    match check(&words(typed), std::slice::from_ref(index)) {
        Err(Fault::Malformed(Malformed(message))) => message,
        other => panic!("{typed:?}: {other:?}"),
    }
}

/// Each idle term's place, whether it missed, and why.
fn idle(index: &Index<'_>, typed: &[&str]) -> Vec<(usize, bool, String)> {
    let selection = run(index, typed);
    assert_eq!(selection.suggestions, [], "{typed:?}");
    let idle = selection.idle.into_iter();
    idle.map(|idle| (idle.term, idle.missed, idle.why))
        .collect()
}

#[test]
fn not_leaves_out_what_each_kind_of_filter_matches() {
    let document = parse(&hall());
    let index = Index::build(&document);
    for (filter, kept) in [
        ("not:members:booth", vec!["label:inside", "label:outside"]),
        ("not:in:hall", vec!["label:outside", "label:held"]),
        (
            "not:bounds:0,0,0..100,100,100",
            vec!["label:outside", "label:held"],
        ),
        ("not:key:light", vec!["label:outside", "label:held"]),
        ("not:key:label=*side", vec!["label:held"]),
        (
            "not:group#9/class:light",
            vec!["label:inside", "label:outside"],
        ),
        ("not:class:light", vec![]),
        ("not:kind:entity", vec![]),
        (
            "not:kind:face",
            vec!["label:inside", "label:outside", "label:held"],
        ),
    ] {
        // Its place among the words changes nothing.
        assert_eq!(found(&index, &["class:light", filter]), kept, "{filter}");
        assert_eq!(found(&index, &[filter, "class:light"]), kept, "{filter}");
    }
    let both = ["class:light", "not:in:hall", "not:members:booth"];
    assert_eq!(found(&index, &both), ["label:outside"]);
    // A scope before `not:` bounds the complement.
    assert_eq!(found(&index, &["group#9/not:key:light"]), ["label:held"]);
    // Beside a descriptor it drops the object like any other filter.
    assert_eq!(
        found(&index, &["label:inside", "label:outside", "not:in:hall"]),
        ["label:outside"]
    );
}

#[test]
fn not_reaches_no_kind_the_other_terms_do_not() {
    let document = parse(&hall());
    let index = Index::build(&document);
    // A brush term takes no face, with or without `not:kind:face`.
    assert_eq!(
        found(&index, &["texture:*", "not:kind:face"]),
        found(&index, &["texture:*"])
    );
    assert_eq!(
        found(&index, &["kind:brush", "not:in:hall"]),
        // No region holds its own brush.
        [
            "brush[200,200,200..208,208,208]",
            "brush[0,0,0..100,100,100]"
        ]
    );
    // `not:group:` does not make `in:` reach for groups, as `group:` does.
    assert!(found(&index, &["in:hall", "not:group:booth"]).contains(&"label:inside".to_string()));
    assert_eq!(
        found(&index, &["kind:group", "not:group:booth"]),
        ["group#10"]
    );
    // Faces go by direction only where a term selects faces.
    let tops = found(&index, &["in:hall", "kind:face", "not:normal:+z"]);
    assert!(!tops.is_empty() && tops.iter().all(|face| !face.ends_with(":+z")));
}

/// Each filter beside terms that take none of the kinds it tests.
#[test]
fn a_not_of_a_kind_the_selection_does_not_take_is_idle() {
    let document = parse(&hall());
    let index = Index::build(&document);
    for (typed, why) in [
        (
            ["class:light", "not:group:booth"],
            "`group:booth` matches only groups, not what they hold, and the selection takes only \
             entities; to leave that out, write not:members:booth",
        ),
        (
            ["in:hall", "not:group:booth"],
            "takes only entities and brushes; to leave that out, write not:members:booth",
        ),
        (
            ["class:light", "group#9/not:group:booth"],
            "write 'group#9/not:members:booth'",
        ),
        (
            ["kind:face", "not:class:light"],
            "`class:light` matches only entities, not their brushes, and the selection takes only \
             faces",
        ),
        (
            ["kind:brush", "not:key:light"],
            "matches only entities, not their brushes",
        ),
        (
            ["group:booth", "not:class:light"],
            "`class:light` matches only entities, and the selection takes only groups",
        ),
        (
            ["class:light", "not:texture:*"],
            "matches only brushes and faces",
        ),
        (
            ["in:hall", "not:normal:+z"],
            "the selection takes only entities and brushes; add kind:face to select faces",
        ),
        (
            ["brush[8,8,8..16,16,16]", "not:class:light"],
            "the selection takes only brushes",
        ),
    ] {
        let found = idle(&index, &typed);
        assert_eq!(found.len(), 1, "{typed:?}: {found:?}");
        assert_eq!((found[0].0, found[0].1), (1, false), "{typed:?}");
        assert!(found[0].2.contains(why), "{typed:?}: {found:?}");
    }
    // `kind:face` beside these would select nothing, so none is advised.
    for first in ["brush[8,8,8..16,16,16]", "kind:brush", "class:light"] {
        let found = idle(&index, &[first, "not:normal:+z"]);
        assert!(!found[0].2.contains("kind:face"), "{first}: {found:?}");
    }
    for typed in [
        ["in:hall", "not:class:light"],
        ["texture:*", "not:texture:wall"],
        ["group:booth", "not:members:empty"],
        ["kind:group", "not:group:booth"],
        ["label:inside", "not:class:light"],
        ["kind:face", "not:normal:+z"],
        ["brush[8,8,8..16,16,16]:+z", "not:normal:+z"],
    ] {
        assert_eq!(idle(&index, &typed), [], "{typed:?}");
    }
}

#[test]
fn a_not_that_is_malformed_says_what_to_write() {
    let document = parse(&hall());
    let index = Index::build(&document);
    for (word, says) in [
        ("not:", "as not:class:light"),
        ("not:label:inside", "write not:key:label=inside"),
        ("not:name:door", "write not:key:name=door"),
        (
            "not:region:hall",
            "write not:in:hall for what lies in the region",
        ),
        ("not:worldspawn", "write not:class:worldspawn"),
        (
            "not:group#9",
            "`not:members:<name>` for what the group holds",
        ),
        (
            "not:layer#default",
            "`not:members:<name>` for what the layer holds",
        ),
        (
            "not:group#9/label:held",
            "write 'not:group#9/key:label=held'",
        ),
        (
            "not:brush[8,8,8..16,16,16]",
            "`not:bounds:<x,y,z..x,y,z>` for a brush",
        ),
        (
            "not:not:class:light",
            "write class:light to select, or not:class:light",
        ),
        (
            "not:group#9/not:class:light",
            "'not:group#9/class:light' to leave out",
        ),
        (
            "not:class:",
            "`not:class:` is not a descriptor or selection term",
        ),
        (
            "not:nonsense",
            "`not:nonsense` is not a descriptor or selection term",
        ),
    ] {
        let message = malformed(&index, &["kind:entity", word]);
        assert!(message.contains(says), "{word}: {message}");
        assert!(message.contains(word.trim_end()), "{word}: {message}");
    }
    for alone in [
        vec!["not:class:light"],
        vec!["not:class:light", "not:in:hall"],
    ] {
        let message = malformed(&index, &alone);
        let typed = alone.join(" ");
        assert!(
            message.contains(&format!("kind:entity {typed}")),
            "{message}"
        );
    }
}

#[test]
fn a_not_naming_nothing_missed_only_for_a_plain_name() {
    let document = parse(&hall());
    let index = Index::build(&document);
    for (filter, missed, why) in [
        (
            "in:hal",
            true,
            "no region `hal` in the map; did you mean `hall`?",
        ),
        ("members:boot", true, "did you mean `booth`?"),
        (
            "class:lihgt",
            true,
            "no class `lihgt` in the map; did you mean `light`?",
        ),
        ("key:lihgt", true, "no key `lihgt` in the map"),
        ("key:lihgt=3*", true, "no key `lihgt` in the map"),
        (
            "group#77/class:light",
            true,
            "no group `group#77` in the map",
        ),
        (
            "members:prefab:*",
            false,
            "`members:prefab:*` names nothing in the map",
        ),
        (
            "texture:neon*",
            false,
            "`texture:neon*` names nothing in the map",
        ),
        (
            "key:light=900",
            false,
            "`key:light=900` matches nothing in the map",
        ),
    ] {
        let typed = format!("not:{filter}");
        let found = idle(&index, &["kind:entity", &typed]);
        assert_eq!(found.len(), 1, "{filter}: {found:?}");
        assert_eq!((found[0].0, found[0].1), (1, missed), "{filter}: {found:?}");
        assert!(found[0].2.contains(why), "{filter}: {found:?}");
        // What a term without `not:` offers as a `/` form is no help here.
        assert!(!found[0].2.contains("instead"), "{filter}: {found:?}");
    }
    // A name that exists, and what it holds lies elsewhere or is nothing.
    for filter in [
        "not:members:empty",
        "not:members:booth",
        "not:key:light=300",
    ] {
        assert_eq!(idle(&index, &["label:outside", filter]), [], "{filter}");
    }
}
