// Repository gate over the FGD: every point and brush class but `worldspawn`
// declares `label`, the name map tooling gives an entity, through the one base
// that declares it; and the level design reference names that base, so mod
// authors inherit it on their own classes. Run by preflight's `cargo test`,
// beside the other FGD gates.
// See: context/lib/build_pipeline.md §Custom FGD

use std::collections::HashSet;

use crate::environment_gates::{
    fgd_class_declarations, fgd_class_keys, fgd_class_name_at, is_identifier_char,
};

const FGD_FILE: &str = "sdk/TrenchBroom/postretro.fgd";
const LEVEL_DESIGN_DOC: &str = "docs/level_design.md";

const LABEL_KEY: &str = "label";

/// The one base declaring `label`. `docs/level_design.md` names it.
const LABEL_BASE: &str = "MapLabel";

/// The class `label` never reaches: the world is its own descriptor.
const UNLABELLED_CLASS: &str = "worldspawn";

/// The classes a class's header lists in `base(…)`, in order. Parentheses of
/// other attributes, and anything quoted, are skipped.
fn fgd_class_bases(fgd: &str, class: &str) -> Vec<String> {
    let Some(name_at) = fgd_class_name_at(fgd, class) else {
        return Vec::new();
    };
    let header_start = fgd[..name_at].rfind("\n@").map_or(0, |at| at + 1);
    let header = &fgd[header_start..name_at];
    let mut quoted = false;
    let mut depth = 0usize;
    let mut chars = header.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            _ if quoted => {}
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            c if depth == 0 && is_identifier_char(c) => {
                let word: String = header[at..]
                    .chars()
                    .take_while(|&c| is_identifier_char(c))
                    .collect();
                for _ in 1..word.chars().count() {
                    chars.next();
                }
                let rest = header[at + word.len()..].trim_start();
                if word == "base"
                    && let Some(list) = rest.strip_prefix('(')
                    && let Some((list, _)) = list.split_once(')')
                {
                    return list
                        .split(',')
                        .map(str::trim)
                        .filter(|base| !base.is_empty())
                        .map(str::to_string)
                        .collect();
                }
            }
            _ => {}
        }
    }
    Vec::new()
}

/// Whether `class`'s own body declares `label`.
fn declares_label(fgd: &str, class: &str) -> bool {
    fgd_class_keys(fgd, class).is_some_and(|keys| keys.iter().any(|key| key == LABEL_KEY))
}

/// Whether `class` declares `label` itself or through any base, at any depth.
fn reaches_label(fgd: &str, class: &str) -> bool {
    let mut seen = HashSet::new();
    let mut pending = vec![class.to_string()];
    while let Some(class) = pending.pop() {
        if !seen.insert(class.clone()) {
            continue;
        }
        if declares_label(fgd, &class) {
            return true;
        }
        pending.extend(fgd_class_bases(fgd, &class));
    }
    false
}

/// Every way `fgd` breaks the rule: `LABEL_BASE` declares `label`, no other
/// class declares it in its own body, every base a class names is declared,
/// and every point and brush class but `worldspawn` reaches `label`.
fn label_violations(fgd: &str) -> Vec<String> {
    let declarations = fgd_class_declarations(fgd);
    let declared: HashSet<&str> = declarations.iter().map(|(_, name)| name.as_str()).collect();
    let mut violations = Vec::new();
    if !declarations
        .iter()
        .any(|(kind, name)| kind == "BaseClass" && name == LABEL_BASE)
        || !declares_label(fgd, LABEL_BASE)
    {
        violations.push(format!(
            "no `@BaseClass = {LABEL_BASE}` declares `{LABEL_KEY}`"
        ));
    }
    for (kind, class) in &declarations {
        if class != LABEL_BASE && declares_label(fgd, class) {
            violations.push(format!(
                "`{class}` declares `{LABEL_KEY}` itself; inherit `{LABEL_BASE}` instead"
            ));
        }
        for base in fgd_class_bases(fgd, class) {
            if !declared.contains(base.as_str()) {
                violations.push(format!("`{class}` names an undeclared base `{base}`"));
            }
        }
        let placed = kind == "PointClass" || kind == "SolidClass";
        if placed && class != UNLABELLED_CLASS && !reaches_label(fgd, class) {
            violations.push(format!(
                "`{class}` does not declare `{LABEL_KEY}`; add `{LABEL_BASE}` to its bases"
            ));
        }
    }
    violations
}

fn read(file: &str) -> String {
    let root = crate::workspace_root().expect("workspace root");
    std::fs::read_to_string(root.join(file))
        .unwrap_or_else(|_| panic!("{file} moved; point this gate at it"))
}

#[test]
fn every_fgd_class_but_worldspawn_declares_label() {
    let violations = label_violations(&read(FGD_FILE));
    assert!(
        violations.is_empty(),
        "{FGD_FILE} breaks the `{LABEL_KEY}` rule:\n{}",
        violations.join("\n")
    );
}

#[test]
fn level_design_doc_names_the_label_base() {
    let doc = read(LEVEL_DESIGN_DOC);
    assert!(
        doc.contains(&format!("`{LABEL_BASE}`")) && doc.contains(&format!("`{LABEL_KEY}`")),
        "{LEVEL_DESIGN_DOC} must name the `{LABEL_BASE}` base and its `{LABEL_KEY}` key"
    );
}

/// A label base, a base inheriting it, and point and brush classes reaching
/// `label` only through bases, one through two levels and beside another base.
const INHERITING_FGD: &str = r#"@SolidClass = worldspawn : "World" [ data_script(string) : "Script" ]
@BaseClass = MapLabel
[
    label(string) : "Label (map tooling)" : "" : "Not the scripting name (base) [0, 1)."
]
@BaseClass = Spawn [ _tags(string) : "Tags" ]
@BaseClass base(MapLabel) = Named [ name(string) : "Name" ]
@PointClass base(Spawn, Named)
    model({ "path": "lamp.obj", "scale": [radius, radius, radius] })
    = lamp : "Lamp = light"
[
    radius(float) : "Radius"
]
@SolidClass base(MapLabel)
    color(1 2 3)
    = slab : "Slab (brush)"
[
]
"#;

#[test]
fn a_class_inheriting_label_only_through_a_base_passes() {
    assert_eq!(fgd_class_bases(INHERITING_FGD, "lamp"), ["Spawn", "Named"]);
    assert_eq!(fgd_class_bases(INHERITING_FGD, "slab"), ["MapLabel"]);
    let violations = label_violations(INHERITING_FGD);
    assert!(violations.is_empty(), "{violations:?}");
}

#[test]
fn a_fixture_class_without_label_fails() {
    let fgd = format!(
        "{INHERITING_FGD}@PointClass base(Spawn)\n    size(-8 -8 -8, 8 8 8)\n    \
         = crate_point : \"Crate\"\n[\n    health(integer) : \"Health\"\n]\n"
    );
    let violations = label_violations(&fgd);
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(
        violations[0].contains("`crate_point`") && violations[0].contains("does not declare"),
        "{violations:?}"
    );
}

#[test]
fn a_class_declaring_label_itself_or_naming_an_unknown_base_fails() {
    let fgd = format!(
        "{INHERITING_FGD}@SolidClass base(Missing) = shelf : \"Shelf\"\n[\n    \
         label(string) : \"Label\"\n]\n"
    );
    let violations = label_violations(&fgd);
    assert_eq!(violations.len(), 2, "{violations:?}");
    assert!(
        violations[0].contains("`shelf` declares `label` itself"),
        "{violations:?}"
    );
    assert!(
        violations[1].contains("undeclared base `Missing`"),
        "{violations:?}"
    );
}
