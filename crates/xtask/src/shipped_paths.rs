//! No shipped binary resolves a path at compile time.
//!
//! `env!("CARGO_MANIFEST_DIR")` bakes the build machine's checkout into the
//! binary, as do `CARGO_MANIFEST_PATH` and a build script's `OUT_DIR`. In a binary an SDK bundle ships, that path names the engine
//! developer's checkout, or a CI runner's, on someone else's machine. The
//! debug engine once wrote `sdk/types/` there at startup, so an engine
//! developer running an older bundle had their checkout's types rewritten.
//! `scripts-build` read its TypeScript prelude from there, so a downloaded
//! bundle could not evaluate a data script at all. Neither showed up in
//! `sdk-check`, which runs on the machine that built the bundle.
//!
//! Test code may use it freely: `cargo test` runs where the sources are. So the
//! guard parses each shipped binary's module tree and skips any item that is
//! compiled only for tests. A line scan can't tell those apart. Embedding a
//! file's contents (`include_str!(concat!(env!("CARGO_MANIFEST_DIR"), ...))`)
//! is allowed: the path is gone once the build ends.
//!
//! See: context/lib/build_pipeline.md §SDK bundle

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use proc_macro2::{TokenStream, TokenTree};
use syn::punctuated::Punctuated;
use syn::visit::Visit;
use syn::{Attribute, Meta, Token};

/// Each binary an SDK bundle ships, by package and binary target. The
/// authoring and release engines are one target built twice.
const SHIPPED_BINARIES: &[(&str, &str)] = &[
    ("postretro-cli", "postretro"),
    ("postretro-engine", "postretro-engine"),
    ("postretro-level-compiler", "prl-build"),
    ("postretro-script-compiler", "scripts-build"),
];

/// The build-time path variables the guard looks for in `env!` and
/// `option_env!`: the manifest directory and file, and the build script's
/// output directory, which lives in the build machine's `target/`.
const BUILD_PATH_VARIABLES: &[&str] = &["CARGO_MANIFEST_DIR", "CARGO_MANIFEST_PATH", "OUT_DIR"];

#[test]
fn no_shipped_binary_resolves_a_path_at_compile_time() {
    let workspace_root = crate::workspace_root().expect("workspace root");
    let packages = load_packages(&workspace_root);

    let mut roots = Vec::new();
    for (package_name, binary) in SHIPPED_BINARIES {
        let package = packages
            .get(*package_name)
            .unwrap_or_else(|| panic!("shipped package `{package_name}` is not in the workspace"));
        let source = package.bins.get(*binary).unwrap_or_else(|| {
            panic!("shipped binary `{binary}` is not a target of `{package_name}`")
        });
        roots.push(source.clone());
    }
    for package_name in linked_packages(&packages) {
        if let Some(lib) = &packages[&package_name].lib {
            roots.push(lib.clone());
        }
    }

    let mut offenders = Vec::new();
    let mut scanned = BTreeSet::new();
    for root in roots {
        scan_module_tree(&root, &mut scanned, &mut offenders);
    }
    assert!(
        scanned.len() > 100,
        "the guard scanned only {} files; module resolution has stopped following `mod` declarations",
        scanned.len()
    );
    assert!(
        offenders.is_empty(),
        "a shipped binary resolves a path at compile time; resolve it at run time \
         (beside the executable, or from an argument) or keep it in test-only code:\n  {}",
        offenders.join("\n  ")
    );
}

/// A workspace package's library and binary entry files.
struct Package {
    lib: Option<PathBuf>,
    bins: BTreeMap<String, PathBuf>,
    /// Workspace packages it links: normal path dependencies. Build and dev
    /// dependencies never reach a shipped binary.
    links: Vec<String>,
}

fn load_packages(workspace_root: &Path) -> BTreeMap<String, Package> {
    let output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .current_dir(workspace_root)
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata emits JSON");

    let mut packages = BTreeMap::new();
    for package in metadata["packages"].as_array().expect("packages array") {
        let mut lib = None;
        let mut bins = BTreeMap::new();
        for target in package["targets"].as_array().expect("targets array") {
            let source = PathBuf::from(target["src_path"].as_str().expect("src_path"));
            let kinds = target["kind"].as_array().expect("target kinds");
            if kinds.iter().any(|kind| kind == "lib" || kind == "rlib") {
                lib = Some(source);
            } else if kinds.iter().any(|kind| kind == "bin") {
                bins.insert(target["name"].as_str().expect("name").to_owned(), source);
            }
        }
        let links = package["dependencies"]
            .as_array()
            .expect("dependencies array")
            .iter()
            .filter(|dependency| dependency["kind"].is_null() && dependency["path"].is_string())
            .map(|dependency| dependency["name"].as_str().expect("name").to_owned())
            .collect();
        packages.insert(
            package["name"].as_str().expect("name").to_owned(),
            Package { lib, bins, links },
        );
    }
    packages
}

/// Every workspace package a shipped binary links, its own package included.
fn linked_packages(packages: &BTreeMap<String, Package>) -> BTreeSet<String> {
    let mut linked = BTreeSet::new();
    let mut pending: Vec<String> = SHIPPED_BINARIES
        .iter()
        .map(|(package, _)| (*package).to_owned())
        .collect();
    while let Some(name) = pending.pop() {
        if !linked.insert(name.clone()) {
            continue;
        }
        if let Some(package) = packages.get(&name) {
            pending.extend(package.links.iter().cloned());
        }
    }
    linked
}

/// Scan `entry` and every module file it declares outside test-only code.
fn scan_module_tree(entry: &Path, scanned: &mut BTreeSet<PathBuf>, offenders: &mut Vec<String>) {
    // An entry file (`lib.rs`, `main.rs`, a `src/bin/*.rs`) keeps its child
    // modules in its own directory, as `mod.rs` does.
    let mut pending = vec![(
        entry.to_path_buf(),
        entry
            .parent()
            .expect("an entry file has a directory")
            .to_path_buf(),
    )];
    while let Some((file, child_directory)) = pending.pop() {
        if !scanned.insert(file.clone()) {
            continue;
        }
        let source = std::fs::read_to_string(&file)
            .unwrap_or_else(|error| panic!("read {}: {error}", file.display()));
        let syntax = syn::parse_file(&source)
            .unwrap_or_else(|error| panic!("parse {}: {error}", file.display()));
        if is_test_only(&syntax.attrs) {
            continue;
        }
        let mut visitor = ShippedCode {
            file: &file,
            module_directories: vec![child_directory],
            child_files: Vec::new(),
            offenders,
        };
        visitor.visit_file(&syntax);
        pending.extend(visitor.child_files);
    }
}

struct ShippedCode<'a> {
    file: &'a Path,
    /// Where the current module's out-of-line children live: the top is the
    /// innermost inline `mod name { ... }`.
    module_directories: Vec<PathBuf>,
    /// Out-of-line module files found, each with its own child directory.
    child_files: Vec<(PathBuf, PathBuf)>,
    offenders: &'a mut Vec<String>,
}

impl ShippedCode<'_> {
    fn directory(&self) -> &Path {
        self.module_directories
            .last()
            .expect("a module directory is always set")
    }

    fn resolve_module_file(&self, module: &syn::ItemMod) -> (PathBuf, PathBuf) {
        let name = module.ident.to_string();
        if let Some(path) = path_attribute(&module.attrs) {
            // `#[path]` is relative to the declaring file's directory, or to
            // the inline module's directory inside one.
            let base = if self.module_directories.len() > 1 {
                self.directory().to_path_buf()
            } else {
                self.file
                    .parent()
                    .expect("a source file has a directory")
                    .to_path_buf()
            };
            let file = base.join(path);
            // rustc treats a `#[path]` file as a `mod.rs`: its own children
            // are its siblings.
            let child_directory = file
                .parent()
                .expect("a module file has a directory")
                .to_path_buf();
            return (file, child_directory);
        }
        let flat = self.directory().join(format!("{name}.rs"));
        if flat.is_file() {
            return (flat, self.directory().join(&name));
        }
        let nested = self.directory().join(&name).join("mod.rs");
        assert!(
            nested.is_file(),
            "{}: module `{name}` is in neither {} nor {}",
            self.file.display(),
            flat.display(),
            nested.display()
        );
        (nested, self.directory().join(&name))
    }

    fn record(&mut self, span: proc_macro2::Span) {
        self.offenders
            .push(format!("{}:{}", self.file.display(), span.start().line));
    }
}

impl<'ast> Visit<'ast> for ShippedCode<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if item_attributes(item).is_some_and(is_test_only) {
            return;
        }
        syn::visit::visit_item(self, item);
    }

    fn visit_item_mod(&mut self, module: &'ast syn::ItemMod) {
        match &module.content {
            Some((_, items)) => {
                let directory = self.directory().join(module.ident.to_string());
                self.module_directories.push(directory);
                for item in items {
                    self.visit_item(item);
                }
                self.module_directories.pop();
            }
            None => {
                let resolved = self.resolve_module_file(module);
                self.child_files.push(resolved);
            }
        }
    }

    fn visit_impl_item(&mut self, item: &'ast syn::ImplItem) {
        let attributes = match item {
            syn::ImplItem::Const(item) => &item.attrs,
            syn::ImplItem::Fn(item) => &item.attrs,
            syn::ImplItem::Type(item) => &item.attrs,
            syn::ImplItem::Macro(item) => &item.attrs,
            _ => return syn::visit::visit_impl_item(self, item),
        };
        if !is_test_only(attributes) {
            syn::visit::visit_impl_item(self, item);
        }
    }

    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if reads_manifest_dir(&mac.path, &mac.tokens) {
            self.record(mac.path.segments[0].ident.span());
        }
    }
}

fn item_attributes(item: &syn::Item) -> Option<&[Attribute]> {
    Some(match item {
        syn::Item::Const(item) => &item.attrs,
        syn::Item::Enum(item) => &item.attrs,
        syn::Item::ExternCrate(item) => &item.attrs,
        syn::Item::Fn(item) => &item.attrs,
        syn::Item::ForeignMod(item) => &item.attrs,
        syn::Item::Impl(item) => &item.attrs,
        syn::Item::Macro(item) => &item.attrs,
        syn::Item::Mod(item) => &item.attrs,
        syn::Item::Static(item) => &item.attrs,
        syn::Item::Struct(item) => &item.attrs,
        syn::Item::Trait(item) => &item.attrs,
        syn::Item::TraitAlias(item) => &item.attrs,
        syn::Item::Type(item) => &item.attrs,
        syn::Item::Union(item) => &item.attrs,
        syn::Item::Use(item) => &item.attrs,
        _ => return None,
    })
}

fn path_attribute(attributes: &[Attribute]) -> Option<String> {
    attributes.iter().find_map(|attribute| {
        let Meta::NameValue(name_value) = &attribute.meta else {
            return None;
        };
        if !name_value.path.is_ident("path") {
            return None;
        }
        match &name_value.value {
            syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(path),
                ..
            }) => Some(path.value()),
            _ => None,
        }
    })
}

/// Whether an item is compiled only for tests: `#[test]`, or a `#[cfg]` that
/// cannot hold outside a test build.
fn is_test_only(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        if attribute.path().is_ident("test") {
            return true;
        }
        if !attribute.path().is_ident("cfg") {
            return false;
        }
        let predicate: Meta = attribute
            .parse_args()
            .unwrap_or_else(|error| panic!("unparseable #[cfg]: {error}"));
        cfg_outside_tests(&predicate) == Some(false)
    })
}

/// The predicate's value in a shipped build: `test` and the `test-fixtures`
/// feature are off, and anything else is unknown (`None`).
fn cfg_outside_tests(predicate: &Meta) -> Option<bool> {
    match predicate {
        Meta::Path(path) if path.is_ident("test") => Some(false),
        Meta::NameValue(name_value) if name_value.path.is_ident("feature") => {
            match &name_value.value {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(feature),
                    ..
                }) if feature.value() == "test-fixtures" => Some(false),
                _ => None,
            }
        }
        Meta::List(list) => {
            let arguments = || {
                list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                    .unwrap_or_else(|error| panic!("unparseable cfg predicate: {error}"))
            };
            if list.path.is_ident("not") {
                arguments()
                    .first()
                    .and_then(cfg_outside_tests)
                    .map(|value| !value)
            } else if list.path.is_ident("all") {
                let values: Vec<_> = arguments().iter().map(cfg_outside_tests).collect();
                if values.contains(&Some(false)) {
                    Some(false)
                } else if values.iter().all(|value| *value == Some(true)) {
                    Some(true)
                } else {
                    None
                }
            } else if list.path.is_ident("any") {
                let values: Vec<_> = arguments().iter().map(cfg_outside_tests).collect();
                if values.contains(&Some(true)) {
                    Some(true)
                } else if values.iter().all(|value| *value == Some(false)) {
                    Some(false)
                } else {
                    None
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Whether a macro call keeps a build-time path (`BUILD_PATH_VARIABLES`)
/// past the build. Macro
/// arguments are unparsed tokens, so nested calls (`concat!(env!(..))`,
/// `format!("{}", env!(..))`) are found by walking the token tree. An
/// `include_*!` consumes the path at build time, so its arguments are skipped.
fn reads_manifest_dir(path: &syn::Path, tokens: &TokenStream) -> bool {
    let Some(name) = path
        .segments
        .last()
        .map(|segment| segment.ident.to_string())
    else {
        return false;
    };
    match name.as_str() {
        "include_str" | "include_bytes" | "include" => false,
        "env" | "option_env" => names_manifest_dir(tokens),
        _ => tokens_read_manifest_dir(tokens),
    }
}

fn tokens_read_manifest_dir(tokens: &TokenStream) -> bool {
    let trees: Vec<TokenTree> = tokens.clone().into_iter().collect();
    let mut index = 0;
    while index < trees.len() {
        if let (
            TokenTree::Ident(name),
            Some(TokenTree::Punct(bang)),
            Some(TokenTree::Group(arguments)),
        ) = (&trees[index], trees.get(index + 1), trees.get(index + 2))
            && bang.as_char() == '!'
        {
            let path: syn::Path = name.clone().into();
            if reads_manifest_dir(&path, &arguments.stream()) {
                return true;
            }
            index += 3;
            continue;
        }
        if let TokenTree::Group(group) = &trees[index]
            && tokens_read_manifest_dir(&group.stream())
        {
            return true;
        }
        index += 1;
    }
    false
}

/// Whether an `env!` argument list names a build-time path variable. The
/// literal is compared by value, so a raw or escaped spelling still matches.
fn names_manifest_dir(tokens: &TokenStream) -> bool {
    tokens.clone().into_iter().any(|tree| match tree {
        TokenTree::Literal(literal) => {
            syn::parse2::<syn::LitStr>(TokenTree::Literal(literal).into())
                .is_ok_and(|name| BUILD_PATH_VARIABLES.contains(&name.value().as_str()))
        }
        _ => false,
    })
}

#[cfg(test)]
mod guard_tests {
    use super::*;

    fn offenders_in(source: &str) -> Vec<usize> {
        let syntax = syn::parse_file(source).expect("fixture parses");
        let mut offenders = Vec::new();
        let mut visitor = ShippedCode {
            file: Path::new("fixture.rs"),
            module_directories: vec![PathBuf::from("/nonexistent")],
            child_files: Vec::new(),
            offenders: &mut offenders,
        };
        visitor.visit_file(&syntax);
        offenders
            .iter()
            .map(|offender| offender.rsplit(':').next().unwrap().parse().unwrap())
            .collect()
    }

    #[test]
    fn shipped_reads_are_found_and_test_only_reads_are_not() {
        let source = r#"
const SDK_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../sdk/lib");
fn root() -> String { format!("{}/x", env!("CARGO_MANIFEST_DIR")) }
#[cfg(debug_assertions)]
fn debug_only() -> &'static str { env!("CARGO_MANIFEST_DIR") }
#[cfg(not(test))]
fn not_test() -> Option<&'static str> { option_env!("CARGO_MANIFEST_DIR") }
const EMBEDDED: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/x.json"));
const OUT: &str = env!("OUT_DIR");
#[cfg(test)]
fn test_only() -> &'static str { env!("CARGO_MANIFEST_DIR") }
#[cfg(any(test, feature = "test-fixtures"))]
fn fixture() -> &'static str { env!("CARGO_MANIFEST_DIR") }
#[test]
fn a_test() { let _ = env!("CARGO_MANIFEST_DIR"); }
struct S;
impl S {
    #[cfg(test)]
    fn test_helper() -> &'static str { env!("CARGO_MANIFEST_DIR") }
    fn shipped() -> &'static str { env!("CARGO_MANIFEST_DIR") }
}
#[cfg(test)]
mod tests { fn helper() -> &'static str { env!("CARGO_MANIFEST_DIR") } }
const RAW: &str = env!(r"CARGO_MANIFEST_DIR");
const MANIFEST: &str = env!("CARGO_MANIFEST_PATH");
const PRELUDE: &str = include_str!(concat!(env!("OUT_DIR"), "/prelude.js"));
"#;
        assert_eq!(offenders_in(source), vec![2, 3, 5, 7, 9, 20, 24, 25]);
    }

    /// rustc reads a `#[path]` file's own `mod` declarations as its siblings,
    /// as for a `mod.rs`.
    #[test]
    fn a_path_module_keeps_its_children_beside_it() {
        let root =
            std::env::temp_dir().join(format!("postretro-shipped-paths-{}", std::process::id()));
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(root.join("lib.rs"), "#[path = \"sub/impl_x.rs\"]\nmod x;\n").unwrap();
        std::fs::write(sub.join("impl_x.rs"), "mod helper;\n").unwrap();
        std::fs::write(
            sub.join("helper.rs"),
            "const P: &str = env!(\"CARGO_MANIFEST_DIR\");\n",
        )
        .unwrap();

        let mut scanned = BTreeSet::new();
        let mut offenders = Vec::new();
        scan_module_tree(&root.join("lib.rs"), &mut scanned, &mut offenders);
        assert_eq!(
            offenders,
            vec![format!("{}:1", sub.join("helper.rs").display())]
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
