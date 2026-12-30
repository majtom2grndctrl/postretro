//! Bundler/transpiler core for `scripts-build`: SWC-driven TS → JS pipeline.
//! Governed by `context/lib/scripting.md`.
//!
//! This library exposes three entry points used by both the `scripts-build`
//! binary and the engine's `build.rs` (which invokes `bundle_prelude` /
//! `write_prelude` directly to avoid a process hop and the engine-wide swc
//! dependency that would imply if these lived in the engine crate).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context, Result, anyhow, bail};
use swc_atoms::Atom;
use swc_bundler::{Bundler, Config, Hook, Load, ModuleData, ModuleRecord, Resolve};
use swc_common::{
    DUMMY_SP, FileName, GLOBALS, Globals, Mark, SourceMap, Span, errors::Handler, sync::Lrc,
    util::take::Take,
};
use swc_ecma_ast::{
    ArrowExpr, ArrowFunctionBody, AssignExpr, AssignOp, AssignTarget, BindingIdent, CallExpr,
    Callee, ComputedPropName, Decl, EsVersion, ExportSpecifier, Expr, ExprStmt, FunctionBody,
    Ident, ImportSpecifier, KeyValueProp, MemberExpr, MemberProp, ModuleDecl, ModuleExportName,
    ModuleItem, ParenExpr, Pass, Pat, Program, ReturnStmt, SimpleAssignTarget, Stmt, TsModuleRef,
};
use swc_ecma_codegen::{Emitter, text_writer::JsWriter};
use swc_ecma_loader::resolve::Resolution;
use swc_ecma_parser::{Parser, StringInput, Syntax, TsSyntax, lexer::Lexer};
use swc_ecma_transforms_base::resolver;
use swc_ecma_transforms_typescript::strip;
use swc_ecma_visit::{VisitMut, VisitMutWith};

mod binding_name_sugar;
use binding_name_sugar::apply_binding_name_sugar;

pub mod light_membership;
#[cfg(test)]
mod sdk_tsconfig_tests;
pub mod sky_document;

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Bundle a user entry script. The caller is responsible for canonicalizing
/// `entry` if a stable absolute path matters (the bin canonicalizes; build.rs
/// callers can choose).
pub fn bundle_entry(entry: &Path) -> Result<String> {
    Ok(bundle_with_dependencies(entry, false)?.js)
}

/// Bundled JavaScript plus the canonical real paths of every source file the
/// bundler loaded, including the entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleWithDependencies {
    pub js: String,
    pub dependencies: Vec<PathBuf>,
}

/// Bundle a user entry script and report every loaded source dependency.
pub fn bundle_entry_with_dependencies(entry: &Path) -> Result<BundleWithDependencies> {
    bundle_with_dependencies(entry, false)
}

/// Bundle the SDK prelude rooted at `<sdk_root>/prelude.ts`. Canonicalizes the
/// entry so swc resolves relative imports against a stable absolute path.
pub fn bundle_prelude(sdk_root: &Path) -> Result<String> {
    let entry_path = sdk_root.join("prelude.ts");
    let entry = std::fs::canonicalize(&entry_path).with_context(|| {
        format!(
            "failed to locate prelude entry `{}` (expected `<sdk-root>/prelude.ts`)",
            entry_path.display(),
        )
    })?;
    Ok(bundle_with_dependencies(&entry, true)?.js)
}

/// Bundle the SDK prelude and write it to `out_path`, creating the parent
/// directory if needed.
pub fn write_prelude(sdk_root: &Path, out_path: &Path) -> Result<()> {
    let js = bundle_prelude(sdk_root)?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create output directory `{}`", parent.display()))?;
    }
    std::fs::write(out_path, js)
        .with_context(|| format!("failed to write output `{}`", out_path.display()))
}

// ---------------------------------------------------------------------------
// Bundler driver
// ---------------------------------------------------------------------------

/// Bundle the entry TypeScript file and its relative imports into a single JS
/// string suitable for QuickJS script-mode evaluation. When `prelude` is true,
/// surviving named exports are rewritten as `globalThis.<name> = <name>` so
/// the resulting script can be evaluated as a prelude that installs SDK
/// vocabulary as globals.
fn bundle_with_dependencies(entry: &Path, prelude: bool) -> Result<BundleWithDependencies> {
    let cm: Lrc<SourceMap> = Default::default();
    let globals = Globals::new();
    let dependencies = Rc::new(RefCell::new(Vec::new()));

    let module = GLOBALS.set(&globals, || -> Result<swc_ecma_ast::Module> {
        let loader = TsLoader {
            cm: cm.clone(),
            dependencies: dependencies.clone(),
            validate_sdk_imports: !prelude,
            apply_binding_name_sugar: !prelude,
        };
        let resolver_impl = RelativeOnlyResolver;
        let mut bundler = Bundler::new(
            &globals,
            cm.clone(),
            loader,
            resolver_impl,
            Config {
                require: false,
                disable_inliner: false,
                external_modules: Vec::new(),
                ..Default::default()
            },
            Box::new(NoopHook),
        );

        let mut entries = HashMap::new();
        entries.insert("main".to_string(), FileName::Real(entry.to_path_buf()));

        let mut bundles = bundler
            .bundle(entries)
            .with_context(|| format!("failed to bundle `{}`", entry.display()))?;

        let bundle = bundles
            .pop()
            .ok_or_else(|| anyhow!("bundler produced no output for `{}`", entry.display()))?;

        let mut module = bundle.module;

        // The bundler may emit CommonJS export glue (e.g.
        // `Object.defineProperty(exports, "__esModule", ...)`) and may leave
        // `import`/`export` declarations for external (bare) specifiers
        // untouched. QuickJS rejects all of these in script mode.
        module.visit_mut_with(&mut StripModuleGlue);
        let setup_level = if prelude {
            // Promote each surviving named export to a `globalThis.x = x`
            // assignment before `StripExternalImports` discards the module
            // declarations. Order matters: `ExportToGlobal` reads exports;
            // `StripExternalImports` then deletes the husks.
            module.visit_mut_with(&mut ExportToGlobal);
            None
        } else {
            // User entries run as plain scripts, but a mod start-script's
            // default export is the manifest handoff slot. Lower it before
            // the final module-declaration strip removes all import/export
            // syntax.
            let setup_level = take_setup_level_export(&mut module.body);
            module.visit_mut_with(&mut DefaultExportToManifestSlot);
            setup_level
        };
        module.visit_mut_with(&mut StripExternalImports);
        if let Some(binding) = setup_level {
            publish_setup_level(&mut module.body, binding);
        }

        Ok(module)
    })?;

    let js = emit_module(&cm, &module)?;
    let mut dependencies = dependencies.borrow().clone();
    dependencies.sort_by(|a, b| a.to_string_lossy().cmp(&b.to_string_lossy()));
    dependencies.dedup();

    Ok(BundleWithDependencies { js, dependencies })
}

fn emit_module(cm: &Lrc<SourceMap>, module: &swc_ecma_ast::Module) -> Result<String> {
    let mut buf = Vec::new();
    {
        let writer = JsWriter::new(cm.clone(), "\n", &mut buf, None);
        let mut emitter = Emitter {
            cfg: swc_ecma_codegen::Config::default(),
            cm: cm.clone(),
            comments: None,
            wr: writer,
        };
        emitter
            .emit_module(module)
            .context("failed to emit bundled module")?;
    }
    String::from_utf8(buf).context("bundler produced non-UTF-8 output (should be impossible)")
}

// ---------------------------------------------------------------------------
// Bundler trait impls
// ---------------------------------------------------------------------------

/// Loads files from disk, parses them as TypeScript, and strips TS-only syntax
/// before handing the AST to the bundler. The strip transform must run per
/// loaded file (not just on the entry) so that imported `.ts` modules are
/// reduced to plain JS before the bundler stitches them together.
struct TsLoader {
    cm: Lrc<SourceMap>,
    dependencies: Rc<RefCell<Vec<PathBuf>>>,
    validate_sdk_imports: bool,
    apply_binding_name_sugar: bool,
}

impl Load for TsLoader {
    fn load(&self, file: &FileName) -> Result<ModuleData, anyhow::Error> {
        // Bare-specifier sentinels from RelativeOnlyResolver: return an empty
        // module so the bundler inlines nothing and leaves no import artifacts.
        if let FileName::Custom(_) = file {
            let fm = self
                .cm
                .new_source_file(Lrc::new(file.clone()), String::new());
            return Ok(ModuleData {
                fm,
                module: swc_ecma_ast::Module {
                    span: swc_common::DUMMY_SP,
                    body: vec![],
                    shebang: None,
                },
                helpers: Default::default(),
            });
        }

        let path = match file {
            FileName::Real(p) => p.clone(),
            other => bail!("unsupported file source `{other:?}` for swc bundler"),
        };
        let path = std::fs::canonicalize(&path)
            .with_context(|| format!("failed to canonicalize `{}`", path.display()))?;
        self.dependencies.borrow_mut().push(path.clone());

        let src = std::fs::read_to_string(&path)
            .with_context(|| format!("failed to read `{}`", path.display()))?;

        let fm = self
            .cm
            .new_source_file(Lrc::new(FileName::Real(path.clone())), src);

        let handler =
            Handler::with_emitter_writer(Box::new(std::io::stderr()), Some(self.cm.clone()));

        let lexer = Lexer::new(
            Syntax::Typescript(TsSyntax {
                tsx: false,
                decorators: false,
                dts: false,
                no_early_errors: false,
                disallow_ambiguous_jsx_like: true,
            }),
            EsVersion::EsNext,
            StringInput::from(&*fm),
            None,
        );
        let mut parser = Parser::new_from(lexer);

        let mut parse_error_count = 0usize;
        for e in parser.take_errors() {
            e.into_diagnostic(&handler).emit();
            parse_error_count += 1;
        }

        let parsed = parser.parse_module().map_err(|e| {
            e.into_diagnostic(&handler).emit();
            anyhow!("failed to parse `{}`", path.display())
        })?;

        if parse_error_count > 0 {
            bail!("{parse_error_count} parse error(s) in `{}`", path.display());
        }

        if self.validate_sdk_imports {
            validate_bare_sdk_imports(&parsed, &path)?;
        }

        // Run resolver + TS strip in the active GLOBALS scope (the bundler
        // sets one up before calling us). Both passes need fresh `Mark`s,
        // which require an active scope.
        let mut program = Program::Module(parsed);
        let unresolved_mark = Mark::new();
        let top_level_mark = Mark::new();
        resolver(unresolved_mark, top_level_mark, true).process(&mut program);
        strip(unresolved_mark, top_level_mark).process(&mut program);

        let mut module = match program {
            Program::Module(m) => m,
            Program::Script(_) => bail!("parsed `{}` as Script, expected Module", path.display()),
        };

        // This must run before bundling: the bundler's inliner can rename a
        // top-level binding, but the binding is the authored descriptor name.
        // Prelude sources are SDK implementation, not authored scripts.
        if self.apply_binding_name_sugar {
            module.visit_mut_with(&mut BindingNameSugar);
        }

        Ok(ModuleData {
            fm,
            module,
            helpers: Default::default(),
        })
    }
}

/// Resolves only relative module specifiers (`./foo`, `../bar`). Bare
/// specifiers (e.g. `"postretro"`) are reserved for engine-injected globals
/// and must not be resolved from disk. We return a `FileName::Custom` sentinel
/// for them — the `TsLoader` returns an empty module for sentinels, so the
/// bundler inlines nothing and `StripExternalImports` later removes any
/// surviving module-decl nodes.
struct RelativeOnlyResolver;

impl Resolve for RelativeOnlyResolver {
    fn resolve(
        &self,
        base: &FileName,
        module_specifier: &str,
    ) -> Result<Resolution, anyhow::Error> {
        if !is_relative_specifier(module_specifier) {
            return Ok(Resolution {
                filename: FileName::Custom(format!("external:{module_specifier}")),
                slug: None,
            });
        }

        let base_dir = match base {
            FileName::Real(p) => p
                .parent()
                .ok_or_else(|| anyhow!("base file `{}` has no parent", p.display()))?
                .to_path_buf(),
            other => bail!("unsupported base file source `{other:?}`"),
        };

        let joined = base_dir.join(module_specifier);
        let resolved = resolve_with_extensions(&joined).ok_or_else(|| {
            anyhow!(
                "could not resolve `{module_specifier}` from `{}`",
                base_dir.display()
            )
        })?;

        let canonical = std::fs::canonicalize(&resolved).with_context(|| {
            format!(
                "failed to canonicalize resolved path `{}`",
                resolved.display()
            )
        })?;

        Ok(Resolution {
            filename: FileName::Real(canonical),
            slug: None,
        })
    }
}

fn is_relative_specifier(s: &str) -> bool {
    s.starts_with("./") || s.starts_with("../") || s == "." || s == ".."
}

/// Tries the candidate path with the extensions a TypeScript author would
/// expect when writing `import { x } from "./y"`. Returns the first existing
/// file. Mirrors the Node + tsc bare-bones resolution used by the project's
/// scripts (no `package.json` "exports" handling — modders write plain `.ts`).
fn resolve_with_extensions(base: &Path) -> Option<PathBuf> {
    if base.is_file() {
        return Some(base.to_path_buf());
    }
    for ext in ["ts", "tsx", "js", "mjs"] {
        let candidate = base.with_extension(ext);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    // Directory entry: try `<dir>/index.<ext>`.
    if base.is_dir() {
        for ext in ["ts", "tsx", "js", "mjs"] {
            let candidate = base.join(format!("index.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn validate_bare_sdk_imports(module: &swc_ecma_ast::Module, path: &Path) -> Result<()> {
    for item in &module.body {
        match item {
            ModuleItem::ModuleDecl(ModuleDecl::Import(import)) => {
                let specifier = import.src.value.to_string_lossy();
                if !is_bare_sdk_specifier(specifier.as_ref()) {
                    continue;
                }

                for imported in &import.specifiers {
                    match imported {
                        ImportSpecifier::Named(named) if named.imported.is_some() => {
                            let local = named.local.sym.as_ref();
                            bail!(
                                "unsupported bare SDK import in `{}` from \"{}\": aliased named import `{}` is not supported; use unaliased named imports because SDK imports are stripped before runtime",
                                path.display(),
                                specifier,
                                local,
                            );
                        }
                        ImportSpecifier::Default(default) => {
                            bail!(
                                "unsupported bare SDK import in `{}` from \"{}\": default import `{}` is not supported; use unaliased named imports because SDK imports are stripped before runtime",
                                path.display(),
                                specifier,
                                default.local.sym,
                            );
                        }
                        ImportSpecifier::Namespace(namespace) => {
                            bail!(
                                "unsupported bare SDK import in `{}` from \"{}\": namespace import `{}` is not supported; use unaliased named imports because SDK imports are stripped before runtime",
                                path.display(),
                                specifier,
                                namespace.local.sym,
                            );
                        }
                        ImportSpecifier::Named(_) => {}
                    }
                }
            }
            ModuleItem::ModuleDecl(ModuleDecl::ExportNamed(export)) => {
                if let Some(src) = &export.src {
                    let specifier = src.value.to_string_lossy();
                    if is_bare_sdk_specifier(specifier.as_ref()) {
                        bail!(
                            "unsupported bare SDK re-export in `{}` from \"{}\": re-export declarations are stripped before runtime; import SDK symbols directly at their use site",
                            path.display(),
                            specifier,
                        );
                    }
                }
            }
            ModuleItem::ModuleDecl(ModuleDecl::ExportAll(export)) => {
                let specifier = export.src.value.to_string_lossy();
                if is_bare_sdk_specifier(specifier.as_ref()) {
                    bail!(
                        "unsupported bare SDK re-export in `{}` from \"{}\": re-export declarations are stripped before runtime; import SDK symbols directly at their use site",
                        path.display(),
                        specifier,
                    );
                }
            }
            ModuleItem::ModuleDecl(ModuleDecl::TsImportEquals(import)) => {
                let TsModuleRef::TsExternalModuleRef(module_ref) = &import.module_ref else {
                    continue;
                };
                let specifier = module_ref.expr.value.to_string_lossy();
                if is_bare_sdk_specifier(specifier.as_ref()) {
                    bail!(
                        "unsupported bare SDK import in `{}` from \"{}\": import assignment `{}` is not supported; use unaliased named imports because SDK imports are stripped before runtime",
                        path.display(),
                        specifier,
                        import.id.sym,
                    );
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Every engine SDK module id. Imports from these resolve to prelude globals
/// and are stripped; the generated declarations type each one, and
/// `sdk/templates/tsconfig.json` maps each one to them (`sdk_tsconfig_tests`).
const BARE_SDK_SPECIFIERS: [&str; 5] = [
    "postretro",
    "postretro/ui",
    "postretro/audio",
    "postretro/combat",
    "postretro/sky",
];

fn is_bare_sdk_specifier(specifier: &str) -> bool {
    BARE_SDK_SPECIFIERS.contains(&specifier)
}

/// No-op `Hook`. The bundler invokes this only for `import.meta` properties,
/// which the engine's scripts never use. An empty prop list is a safe default.
struct NoopHook;

impl Hook for NoopHook {
    fn get_import_meta_props(
        &self,
        _span: Span,
        _record: &ModuleRecord,
    ) -> Result<Vec<KeyValueProp>, anyhow::Error> {
        Ok(Vec::new())
    }
}

// ---------------------------------------------------------------------------
// AST visitors
// ---------------------------------------------------------------------------

/// Lowers the TypeScript-only omitted-name descriptor form into the explicit
/// runtime form while the source binding name is still available. Only direct
/// identifier declarations qualify; helpers and other expression positions
/// deliberately remain explicit-name-only.
struct BindingNameSugar;

impl VisitMut for BindingNameSugar {
    fn visit_mut_module_items(&mut self, items: &mut Vec<ModuleItem>) {
        for item in items {
            let var = match item {
                ModuleItem::Stmt(Stmt::Decl(Decl::Var(var))) => Some(var),
                ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export)) => match &mut export.decl {
                    Decl::Var(var) => Some(var),
                    _ => None,
                },
                _ => None,
            };
            if let Some(var) = var {
                apply_binding_name_sugar(var);
            }
        }
    }
}

/// Rewrites every surviving named-export form into a bare statement (or
/// statements) that:
///   1. Keeps the underlying declaration so the binding still exists at the
///      module's top level.
///   2. Adds a trailing `globalThis.<exported_name> = <local_name>` assignment
///      so subsequent script evaluations against the same QuickJS context
///      can resolve the symbol as a plain global.
///
/// Forms handled:
///   * `export const x = expr;` / `export let|var x = expr;`
///   * `export function f() {}`
///   * `export class C {}`
///   * `export { foo, bar as baz };` (no `from`)
///
/// Forms that bail with a panic (callers should not feed them to the prelude
/// bundler):
///   * `export default ...` — the prelude is a vocabulary surface; default
///     exports have no global name to bind.
///   * `export * from "..."` and `export { x } from "..."` with a surviving
///     source — relative re-exports should have been inlined by the bundler;
///     a bare-specifier source is not a valid SDK shape.
///   * `export = ...` (TS export-assignment) — never produced by the SDK
///     sources, listed for completeness.
struct ExportToGlobal;

impl VisitMut for ExportToGlobal {
    fn visit_mut_module_items(&mut self, items: &mut Vec<ModuleItem>) {
        let mut out: Vec<ModuleItem> = Vec::with_capacity(items.len());
        for item in items.drain(..) {
            match item {
                ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export_decl)) => {
                    let names = decl_binding_names(&export_decl.decl);
                    // Keep the underlying declaration; drop the `export` wrapper.
                    out.push(ModuleItem::Stmt(Stmt::Decl(export_decl.decl)));
                    for name in names {
                        out.push(global_assignment(&name, &name));
                    }
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportNamed(named)) => {
                    if named.src.is_some() {
                        panic!(
                            "ExportToGlobal: re-export with source survived bundling \
                             (specifiers={:?}); bare-specifier re-exports are unsupported \
                             in the prelude entry",
                            named.specifiers,
                        );
                    }
                    for spec in named.specifiers {
                        match spec {
                            swc_ecma_ast::ExportSpecifier::Named(named_spec) => {
                                let local = export_name_to_string(&named_spec.orig);
                                let exported = match &named_spec.exported {
                                    Some(name) => export_name_to_string(name),
                                    None => local.clone(),
                                };
                                out.push(global_assignment(&exported, &local));
                            }
                            swc_ecma_ast::ExportSpecifier::Default(default_spec) => {
                                panic!(
                                    "ExportToGlobal: `export default` specifier (`{}`) \
                                     unsupported in prelude",
                                    default_spec.exported.sym,
                                );
                            }
                            swc_ecma_ast::ExportSpecifier::Namespace(_) => {
                                panic!(
                                    "ExportToGlobal: namespace re-export `export * as X` \
                                     unsupported in prelude",
                                );
                            }
                        }
                    }
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultDecl(_))
                | ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultExpr(_)) => {
                    panic!("ExportToGlobal: `export default` is unsupported in the prelude entry");
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportAll(all)) => {
                    let src = all.src.value.to_string_lossy();
                    panic!(
                        "ExportToGlobal: `export * from \"{src}\"` survived bundling and is \
                         unsupported in the prelude entry"
                    );
                }
                ModuleItem::ModuleDecl(ModuleDecl::TsExportAssignment(_)) => {
                    panic!("ExportToGlobal: `export =` is unsupported in the prelude entry");
                }
                other => out.push(other),
            }
        }
        *items = out;
    }
}

/// Collect the set of binding names introduced by a `Decl` so the
/// `globalThis.<name> = <name>` assignments emitted by `ExportToGlobal` cover
/// every name an `export` keyword would have published.
fn decl_binding_names(decl: &Decl) -> Vec<String> {
    match decl {
        Decl::Class(c) => vec![c.ident.sym.to_string()],
        Decl::Fn(f) => vec![f.ident.sym.to_string()],
        Decl::Var(v) => v
            .decls
            .iter()
            .map(|d| match &d.name {
                Pat::Ident(BindingIdent { id, .. }) => id.sym.to_string(),
                // Destructuring at the top of the SDK lib is not part of the
                // surface contract; bail loudly so authors notice.
                other => panic!(
                    "ExportToGlobal: only simple identifier patterns are \
                     supported in `export const`/`let`/`var`, got {other:?}"
                ),
            })
            .collect(),
        Decl::Using(_) => {
            panic!("ExportToGlobal: `using` declarations are unsupported in the prelude")
        }
        // Type-only declarations are stripped by the TS strip pass before the
        // bundler runs, but we cover the cases for completeness.
        Decl::TsInterface(_) | Decl::TsTypeAlias(_) | Decl::TsEnum(_) | Decl::TsModule(_) => {
            Vec::new()
        }
    }
}

fn export_name_to_string(name: &ModuleExportName) -> String {
    match name {
        ModuleExportName::Ident(i) => i.sym.to_string(),
        ModuleExportName::Str(s) => s.value.to_string_lossy().into_owned(),
    }
}

/// Build `globalThis.<exported> = <local>;` as a top-level expression statement.
fn global_assignment(exported: &str, local: &str) -> ModuleItem {
    assign_global(
        exported,
        Expr::Ident(Ident::new(local.into(), DUMMY_SP, Default::default())),
    )
}

fn assign_global(exported: &str, value: Expr) -> ModuleItem {
    let global_this = Expr::Ident(Ident::new(
        "globalThis".into(),
        swc_common::DUMMY_SP,
        Default::default(),
    ));
    let target = MemberExpr {
        span: swc_common::DUMMY_SP,
        obj: Box::new(global_this),
        // Use computed property access so reserved words and arbitrary
        // export names always parse cleanly.
        prop: MemberProp::Computed(ComputedPropName {
            span: swc_common::DUMMY_SP,
            expr: Box::new(Expr::Lit(swc_ecma_ast::Lit::Str(swc_ecma_ast::Str {
                span: swc_common::DUMMY_SP,
                value: exported.into(),
                raw: None,
            }))),
        }),
    };
    let assign = AssignExpr {
        span: swc_common::DUMMY_SP,
        op: AssignOp::Assign,
        left: AssignTarget::Simple(SimpleAssignTarget::Member(target)),
        right: Box::new(value),
    };
    ModuleItem::Stmt(Stmt::Expr(ExprStmt {
        span: swc_common::DUMMY_SP,
        expr: Box::new(Expr::Assign(assign)),
    }))
}

/// Lowers a user-entry `export default <expr>` into the engine-reserved
/// script-mode slot consumed by mod init. `scripts-build` has no entry-kind
/// mode, so this applies to every user bundle; non-mod-init consumers simply
/// ignore the slot.
struct DefaultExportToManifestSlot;

impl VisitMut for DefaultExportToManifestSlot {
    fn visit_mut_module_items(&mut self, items: &mut Vec<ModuleItem>) {
        let mut lowered = Vec::with_capacity(items.len());
        for item in std::mem::take(items) {
            match item {
                ModuleItem::ModuleDecl(ModuleDecl::ExportDefaultExpr(default)) => {
                    lowered.push(manifest_assignment_stmt(*default.expr));
                }
                ModuleItem::ModuleDecl(ModuleDecl::ExportNamed(named)) if named.src.is_none() => {
                    let mut consumed_default = false;
                    for specifier in &named.specifiers {
                        if let ExportSpecifier::Named(specifier) = specifier {
                            let exported = specifier.exported.as_ref().map(export_name_to_string);
                            if exported.as_deref() == Some("default") {
                                let local = match &specifier.orig {
                                    ModuleExportName::Ident(ident) => ident.sym.clone(),
                                    ModuleExportName::Str(_) => continue,
                                };
                                lowered.push(manifest_assignment_stmt(Expr::Ident(Ident::new(
                                    local,
                                    specifier.span,
                                    Default::default(),
                                ))));
                                consumed_default = true;
                            }
                        }
                    }
                    if !consumed_default {
                        lowered.push(ModuleItem::ModuleDecl(ModuleDecl::ExportNamed(named)));
                    }
                }
                other => lowered.push(other),
            }
        }
        *items = lowered;
    }
}

/// Find the entry's local `setupLevel` binding before stripping exports.
fn take_setup_level_export(items: &mut [ModuleItem]) -> Option<Ident> {
    for item in items {
        match item {
            ModuleItem::ModuleDecl(ModuleDecl::ExportDecl(export))
                if decl_binding_names(&export.decl)
                    .iter()
                    .any(|name| name == "setupLevel") =>
            {
                *item = Stmt::Decl(export.decl.take()).into();
                return Some(Ident::new(
                    "setupLevel".into(),
                    DUMMY_SP,
                    Default::default(),
                ));
            }
            ModuleItem::ModuleDecl(ModuleDecl::ExportNamed(named)) if named.src.is_none() => {
                for specifier in &named.specifiers {
                    let ExportSpecifier::Named(specifier) = specifier else {
                        continue;
                    };
                    let exported = specifier.exported.as_ref().unwrap_or(&specifier.orig);
                    if export_name_to_string(exported) == "setupLevel"
                        && let ModuleExportName::Ident(local) = &specifier.orig
                    {
                        return Some(local.clone());
                    }
                }
            }
            _ => {}
        }
    }
    None
}

fn publish_setup_level(items: &mut Vec<ModuleItem>, binding: Ident) {
    let mut stmts: Vec<_> = items.drain(..).map(ModuleItem::expect_stmt).collect();
    stmts.push(Stmt::Return(ReturnStmt {
        span: DUMMY_SP,
        arg: Some(Box::new(Expr::Ident(binding))),
    }));

    // A bundled dependency can still have a binding called `setupLevel`.
    // Keep bundle bindings local so publishing the entry cannot overwrite it.
    let scope = Expr::Arrow(ArrowExpr {
        body: Box::new(ArrowFunctionBody::FunctionBody(FunctionBody {
            span: DUMMY_SP,
            stmts,
        })),
        ..Default::default()
    });
    let entry = Expr::Call(CallExpr {
        callee: Callee::Expr(Box::new(Expr::Paren(ParenExpr {
            span: DUMMY_SP,
            expr: Box::new(scope),
        }))),
        ..Default::default()
    });
    items.push(assign_global("setupLevel", entry));
}

fn manifest_assignment_stmt(expr: Expr) -> ModuleItem {
    assign_global("__postretroModManifest", expr)
}

/// Removes `ImportDecl` and `ExportDecl`/re-export nodes left in the bundled
/// output. Anything that reaches this visitor is necessarily a bare specifier
/// (relative imports were inlined by the bundler), and bare specifiers map to
/// engine-injected globals — they only exist in the source for IDE type
/// checking.
struct StripExternalImports;

impl VisitMut for StripExternalImports {
    fn visit_mut_module_items(&mut self, items: &mut Vec<ModuleItem>) {
        items.retain(|item| !matches!(item, ModuleItem::ModuleDecl(_)));
    }
}

/// Removes CommonJS export-glue statements that `swc_bundler` synthesizes
/// during chunk merge. QuickJS evaluates the output in script mode where
/// `exports` is not a defined binding, so any reference to it would throw a
/// `ReferenceError`. We strip these statements rather than rewrite them
/// because the engine never reads from `exports` — bare-specifier imports are
/// already the entry point for cross-module communication.
///
/// Patterns removed:
/// - `Object.defineProperty(exports, "__esModule", { value: true });`
/// - Bare `"use strict";` is left alone (QuickJS accepts it).
struct StripModuleGlue;

impl VisitMut for StripModuleGlue {
    fn visit_mut_module_items(&mut self, items: &mut Vec<ModuleItem>) {
        items.retain(|item| !is_module_glue(item));
    }
}

fn is_module_glue(item: &ModuleItem) -> bool {
    let stmt = match item {
        ModuleItem::Stmt(Stmt::Expr(ExprStmt { expr, .. })) => expr,
        _ => return false,
    };
    let call = match &**stmt {
        Expr::Call(c) => c,
        _ => return false,
    };
    // Match `Object.defineProperty(exports, ...)`.
    let callee = match &call.callee {
        swc_ecma_ast::Callee::Expr(e) => e,
        _ => return false,
    };
    let member = match &**callee {
        Expr::Member(m) => m,
        _ => return false,
    };
    let obj_is_object = matches!(&*member.obj, Expr::Ident(i) if i.sym.as_ref() == "Object");
    let prop_is_define = matches!(
        &member.prop,
        MemberProp::Ident(i) if i.sym.as_ref() == "defineProperty",
    );
    if !(obj_is_object && prop_is_define) {
        return false;
    }
    // First positional arg must be the identifier `exports`.
    let first_arg = match call.args.first() {
        Some(a) => &a.expr,
        None => return false,
    };
    matches!(&**first_arg, Expr::Ident(i) if i.sym.as_ref() == "exports")
}

// Keep `Atom` referenced even though it's only needed to depend on swc_atoms
// at the right version (matches what swc_bundler exposes through `Config`).
const _: fn() = || {
    let _: Option<Atom> = None;
};

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_tempdir(label: &str) -> PathBuf {
        // Avoid an external `tempfile` dep — compose a unique path under the
        // OS temp dir from time + a process-wide counter.
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "postretro-script-compiler-{label}-{nanos}-{n}-{}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create tempdir");
        dir
    }

    #[test]
    fn bundle_inlines_relative_imports_and_drops_import_statements() {
        let dir = unique_tempdir("relative");
        let entry = dir.join("entry.ts");
        let dep = dir.join("dep.ts");

        fs::write(
            &dep,
            r#"
            export const greeting: string = "hi";
            export function shout(): string { return greeting + "!"; }
            "#,
        )
        .unwrap();

        fs::write(
            &entry,
            r#"
            import { shout } from "./dep";
            const result = shout();
            "#,
        )
        .unwrap();

        let canonical_entry = fs::canonicalize(&entry).unwrap();
        let js = bundle_entry(&canonical_entry).expect("bundle should succeed");

        // No surviving module-level syntax.
        assert!(
            !js.contains("import "),
            "bundled output still contains an `import` statement: {js}"
        );
        assert!(
            !js.contains("export "),
            "bundled output still contains an `export` declaration: {js}"
        );

        // The dep's body must be inlined: the literal "hi" survives.
        assert!(
            js.contains("\"hi\""),
            "bundled output is missing inlined dep contents: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_drops_bare_specifier_imports() {
        let dir = unique_tempdir("bare");
        let entry = dir.join("entry.ts");

        fs::write(
            &entry,
            r#"
            import { defineEntity } from "postretro";
            defineEntity({
                classname: "light_point",
            });
            "#,
        )
        .unwrap();

        let canonical_entry = fs::canonicalize(&entry).unwrap();
        let js = bundle_entry(&canonical_entry).expect("bundle should succeed");

        assert!(
            !js.contains("import "),
            "bundled output still contains a bare-specifier import: {js}"
        );
        assert!(
            !js.contains("\"postretro\""),
            "bundled output still references the bare `postretro` specifier: {js}"
        );
        // The call to the engine-injected global must remain.
        assert!(
            js.contains("defineEntity"),
            "bundled output dropped the defineEntity call site: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    // `setGhostAudio` resolves from `postretro/audio`; the import is an
    // SDK module id like `postretro/ui`, stripped to the prelude global.
    #[test]
    fn bundle_drops_postretro_audio_bare_specifier_imports() {
        let dir = unique_tempdir("bare-audio");
        let entry = dir.join("entry.ts");

        fs::write(
            &entry,
            r#"
            import { defineReaction } from "postretro";
            import { setGhostAudio } from "postretro/audio";
            const swell = defineReaction("echo.swell", setGhostAudio({ volume: 0.9, periodMs: 1500 }));
            void swell;
            "#,
        )
        .unwrap();

        let canonical_entry = fs::canonicalize(&entry).unwrap();
        let js = bundle_entry(&canonical_entry).expect("bundle should succeed");

        assert!(
            !js.contains("import ") && !js.contains("\"postretro/audio\""),
            "bundled output still references the bare `postretro/audio` specifier: {js}"
        );
        assert!(
            js.contains("setGhostAudio"),
            "bundled output dropped the audio call site: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    // The allegiance names resolve from `postretro/combat`, an SDK
    // module id stripped to the prelude globals like `postretro/audio`.
    #[test]
    fn bundle_drops_postretro_combat_bare_specifier_imports() {
        let dir = unique_tempdir("bare-combat");
        let entry = dir.join("entry.ts");

        fs::write(
            &entry,
            r#"
            import { defineReaction } from "postretro";
            import { playerFaction, setFriendlyFire } from "postretro/combat";
            const betray = defineReaction("drones.betray", setFriendlyFire("drones", playerFaction, { damage: 1 }));
            void betray;
            "#,
        )
        .unwrap();

        let canonical_entry = fs::canonicalize(&entry).unwrap();
        let js = bundle_entry(&canonical_entry).expect("bundle should succeed");

        assert!(
            !js.contains("import ") && !js.contains("\"postretro/combat\""),
            "bundled output still references the bare `postretro/combat` specifier: {js}"
        );
        assert!(
            js.contains("setFriendlyFire") && js.contains("playerFaction"),
            "bundled output dropped the combat call site: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_drops_postretro_ui_bare_specifier_imports() {
        let dir = unique_tempdir("bare-ui");
        let entry = dir.join("entry.ts");

        fs::write(
            &entry,
            r#"
            import { Text, defineTheme, getDesignTokens } from "postretro/ui";
            const theme = defineTheme({
                color: { ok: [0.0, 1.0, 0.0, 1.0] },
                font: { primary: "JetBrains Mono" },
            });
            const tokens = getDesignTokens(theme);
            const label = Text({
                content: "HP",
                color: tokens.color.ok,
                font: tokens.font.primary,
            });
            "#,
        )
        .unwrap();

        let canonical_entry = fs::canonicalize(&entry).unwrap();
        let js = bundle_entry(&canonical_entry).expect("bundle should succeed");

        assert!(
            !js.contains("import "),
            "bundled output still contains a bare-specifier import: {js}"
        );
        assert!(
            !js.contains("\"postretro/ui\""),
            "bundled output still references the bare `postretro/ui` specifier: {js}"
        );
        assert!(
            js.contains("Text"),
            "bundled output dropped the UI call site: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_lowers_default_export_to_mod_manifest_slot() {
        let dir = unique_tempdir("default-export");
        let entry = dir.join("entry.ts");
        let catalog = dir.join("catalog.ts");

        fs::write(
            &catalog,
            r#"
            export const maps = defineMapCatalog([
                { id: "e1m1", path: "maps/e1m1.prl", name: "Entryway" },
            ]);
            "#,
        )
        .unwrap();
        fs::write(
            &entry,
            r#"
            import { defineMod, defineMapCatalog } from "postretro";
            import { maps } from "./catalog";
            export default defineMod({ name: "DefaultExport", maps });
            "#,
        )
        .unwrap();

        let canonical_entry = fs::canonicalize(&entry).unwrap();
        let js = bundle_entry(&canonical_entry).expect("bundle should succeed");

        assert!(
            js.contains("__postretroModManifest"),
            "default export was not lowered to the manifest slot: {js}"
        );
        assert!(
            js.contains("defineMod"),
            "default export expression should remain the assigned value: {js}"
        );
        assert!(
            !js.contains("import "),
            "bundled output still contains an `import` statement: {js}"
        );
        assert!(
            !js.contains("export "),
            "bundled output still contains an `export` declaration: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    // Regression: a list exporting both names lost its default export.
    #[test]
    fn bundle_publishes_setup_level_and_default_from_one_export_list() {
        let dir = unique_tempdir("export-list");
        let entry = dir.join("entry.ts");
        fs::write(
            &entry,
            r#"
            const mod = { name: "ListExport" };
            function build() { return { reactions: [] }; }
            export { mod as default, build as setupLevel };
            "#,
        )
        .unwrap();

        let js = bundle_entry(&fs::canonicalize(&entry).unwrap()).expect("bundle should succeed");
        let runtime = rquickjs::Runtime::new().unwrap();
        let context = rquickjs::Context::full(&runtime).unwrap();
        let published: String = context
            .with(|ctx| {
                ctx.eval(format!(
                    "{js}\n`${{globalThis.__postretroModManifest.name}} ${{setupLevel().reactions.length}}`"
                ))
            })
            .unwrap_or_else(|error| panic!("{error}: {js}"));
        assert_eq!(published, "ListExport 0");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_rejects_unsupported_bare_sdk_import_forms() {
        for specifier in BARE_SDK_SPECIFIERS {
            for (label, source, expected) in [
                (
                    "default",
                    format!(r#"import SDK from "{specifier}"; void SDK;"#),
                    "default import",
                ),
                (
                    "namespace",
                    format!(r#"import * as SDK from "{specifier}"; void SDK;"#),
                    "namespace import",
                ),
                (
                    "aliased",
                    format!(r#"import {{ world as w }} from "{specifier}"; void w;"#),
                    "aliased named import",
                ),
            ] {
                let dir = unique_tempdir(&format!(
                    "unsupported-{}-{}",
                    specifier.replace('/', "-"),
                    label
                ));
                let entry = dir.join("entry.ts");
                fs::write(&entry, source).unwrap();

                let canonical_entry = fs::canonicalize(&entry).unwrap();
                let err = bundle_entry(&canonical_entry).expect_err("bundle should reject import");
                let message = err
                    .chain()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(
                    message.contains(expected),
                    "diagnostic for {specifier} {label} import should mention `{expected}`: {message}"
                );
                assert!(
                    message.contains(specifier),
                    "diagnostic for {specifier} {label} import should mention the SDK specifier: {message}"
                );

                let _ = fs::remove_dir_all(&dir);
            }
        }
    }

    #[test]
    fn bundle_rejects_bare_sdk_re_exports_before_they_are_stripped() {
        for specifier in BARE_SDK_SPECIFIERS {
            for (label, source) in [
                (
                    "named",
                    format!(r#"export {{ Text as T }} from "{specifier}";"#),
                ),
                ("star", format!(r#"export * from "{specifier}";"#)),
            ] {
                let dir = unique_tempdir(&format!(
                    "unsupported-reexport-{}-{}",
                    specifier.replace('/', "-"),
                    label
                ));
                let entry = dir.join("entry.ts");
                fs::write(&entry, source).unwrap();

                let canonical_entry = fs::canonicalize(&entry).unwrap();
                let err =
                    bundle_entry(&canonical_entry).expect_err("bundle should reject re-export");
                let message = err
                    .chain()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(
                    message.contains("re-export"),
                    "diagnostic for {specifier} {label} re-export should mention re-export: {message}"
                );
                assert!(
                    message.contains(specifier),
                    "diagnostic for {specifier} {label} re-export should mention the SDK specifier: {message}"
                );

                let _ = fs::remove_dir_all(&dir);
            }
        }
    }

    #[test]
    fn bundle_rejects_bare_sdk_import_assignment_before_typescript_strip() {
        // Regression: TS import-assignment emitted a runtime `require("postretro/ui")`.
        let dir = unique_tempdir("unsupported-import-assignment");
        let entry = dir.join("entry.ts");

        fs::write(
            &entry,
            r#"
            import UI = require("postretro/ui");
            void UI;
            "#,
        )
        .unwrap();

        let canonical_entry = fs::canonicalize(&entry).unwrap();
        let err = bundle_entry(&canonical_entry).expect_err("bundle should reject import");
        let message = err
            .chain()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            message.contains("import assignment"),
            "diagnostic should mention import assignment: {message}"
        );
        assert!(
            message.contains("postretro/ui"),
            "diagnostic should mention the SDK specifier: {message}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prelude_mode_rewrites_named_exports_as_global_assignments() {
        let dir = unique_tempdir("prelude");
        let world = dir.join("world.ts");
        let helpers = dir.join("helpers.ts");
        let entry = dir.join("prelude.ts");

        fs::write(
            &world,
            r#"
            export const world = { tag: "w" };
            export function spawn() { return 1; }
            "#,
        )
        .unwrap();

        fs::write(
            &helpers,
            r#"
            export function flicker() { return 0.5; }
            export function pulse() { return 1.0; }
            "#,
        )
        .unwrap();

        fs::write(
            &entry,
            r#"
            export { world, spawn } from "./world";
            export { flicker, pulse } from "./helpers";
            "#,
        )
        .unwrap();

        // `bundle_prelude` resolves `<sdk_root>/prelude.ts` itself, so pass the
        // tempdir as the SDK root.
        let js = bundle_prelude(&dir).expect("prelude bundle should succeed");

        assert!(
            !js.contains("import "),
            "prelude bundle still contains an `import` statement: {js}"
        );
        assert!(
            !js.contains("export "),
            "prelude bundle still contains an `export` declaration: {js}"
        );
        for name in ["world", "spawn", "flicker", "pulse"] {
            assert!(
                js.contains(&format!("globalThis[\"{name}\"]"))
                    || js.contains(&format!("globalThis['{name}']")),
                "prelude bundle missing globalThis assignment for `{name}`: {js}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_strips_typescript_only_syntax() {
        // Regression guard: type annotations and `interface` declarations
        // must not appear in the JS the engine evaluates.
        let dir = unique_tempdir("ts-strip");
        let entry = dir.join("entry.ts");

        fs::write(
            &entry,
            r#"
            interface Point { x: number; y: number; }
            const p: Point = { x: 1, y: 2 };
            const sum: number = p.x + p.y;
            "#,
        )
        .unwrap();

        let canonical_entry = fs::canonicalize(&entry).unwrap();
        let js = bundle_entry(&canonical_entry).expect("bundle should succeed");

        assert!(
            !js.contains("interface "),
            "bundled output contains TS-only `interface` syntax: {js}"
        );
        assert!(
            !js.contains(": number"),
            "bundled output retained TS-only type annotation: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_derives_descriptor_names_from_top_level_bindings() {
        let dir = unique_tempdir("binding-name-sugar");
        let entry = dir.join("entry.ts");
        fs::write(
            &entry,
            r#"
            const progression = defineStore({ xp: 0 });
            const reward = defineImpactEvent({ tag: "enemy" }, () => []);
            const damageNumber = definePresentationTemplate({ root: { kind: "spacer" }, lifetimeMs: 1, motion: { rise: 0, easing: "linear" }, fade: { startMs: 0 }, spawnScatter: { radius: 0 } });
            export const exported = defineStore({ credits: 0 });
            export default defineMod({ stores: [progression, exported], events: [reward], presentationTemplates: [damageNumber] });
            "#,
        )
        .unwrap();

        let js = bundle_entry(&fs::canonicalize(&entry).unwrap()).expect("bundle should succeed");
        for name in ["progression", "reward", "damageNumber", "exported"] {
            assert!(
                js.contains(&format!("\"{name}\"")),
                "bundle should insert `{name}` as a descriptor name: {js}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn binding_name_sugar_leaves_non_qualifying_calls_explicit() {
        let dir = unique_tempdir("binding-name-sugar-negative");
        let entry = dir.join("entry.ts");
        fs::write(
            &entry,
            r#"
            const computedName = "computed";
            const s = defineStore(computedName, { xp: 0 });
            const explicit = defineImpactEvent("explicit", { tag: "enemy" }, () => []);
            function helper() {
                const helperStore = defineStore({ xp: 0 });
                return helperStore;
            }
            const descriptors = { store: defineStore({ xp: 0 }) };
            const { store: destructured } = { store: defineStore({ xp: 0 }) };
            defineStore({ xp: 0 });
            "#,
        )
        .unwrap();

        let js = bundle_entry(&fs::canonicalize(&entry).unwrap()).expect("bundle should succeed");
        for name in ["s", "helperStore", "descriptors", "destructured"] {
            assert!(
                !js.contains(&format!("\"{name}\"")),
                "non-qualifying call must not receive `{name}`: {js}"
            );
        }
        assert!(
            js.contains("\"explicit\""),
            "explicit descriptor name should remain unchanged: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn binding_name_sugar_names_defense_layers_damage_types_and_statuses() {
        let dir = unique_tempdir("binding-name-sugar-defense");
        let entry = dir.join("entry.ts");
        fs::write(
            &entry,
            r#"
            export const shield = defineDefenseLayer();
            let armor = defineDefenseLayer({});
            var shock = defineDamageType({ shield: 2, health: 0.75 });
            export const plasma = defineDamageType({ shield: 1.5 }, {});
            export const burning = defineStatus({ damage: 4, tickMs: 500 });
            const held = { damage: 0, tickMs: 500 };
            export const wet = defineStatus(held);
            export const named = defineStatus("soaked", { damage: 0, tickMs: 500 });
            "#,
        )
        .unwrap();

        let js = bundle_entry(&fs::canonicalize(&entry).unwrap()).expect("bundle should succeed");
        for (call, name) in [
            ("defineDefenseLayer", "shield"),
            ("defineDefenseLayer", "armor"),
            ("defineDamageType", "shock"),
            ("defineDamageType", "plasma"),
            ("defineStatus", "burning"),
            ("defineStatus", "soaked"),
        ] {
            assert!(
                js.contains(&format!("{call}(\"{name}\"")),
                "bundle should name `{name}` by its binding: {js}"
            );
        }

        assert!(
            !js.contains("defineStatus(\"wet\""),
            "a held options object is not an object literal, so it stays unnamed: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn npc_equipment_sdk_binding_sugar_names_direct_sets_and_gear_only() {
        let dir = unique_tempdir("equipment-binding-sugar");
        let entry = dir.join("entry.ts");
        fs::write(
            &entry,
            r#"
          export const visor = defineGear();
          export const empty = defineEquipment();
          const kit = defineEquipment({ weapons: [] });
          const explicit = defineEquipment("named", {});
          const namedGear = defineGear("namedVisor");
          const held = {}; const unsugared = defineEquipment(held);
          const nested = { kit: defineEquipment({}) };
          const objGear = defineGear({});
        "#,
        )
        .unwrap();
        let js = bundle_entry(&fs::canonicalize(&entry).unwrap()).unwrap();
        for (call, name) in [
            ("defineGear", "visor"),
            ("defineGear", "namedVisor"),
            ("defineEquipment", "empty"),
            ("defineEquipment", "kit"),
            ("defineEquipment", "named"),
        ] {
            assert!(js.contains(&format!("{call}(\"{name}\"")), "{js}");
        }
        assert!(!js.contains("defineEquipment(\"unsugared\""), "{js}");
        assert!(!js.contains("defineEquipment(\"nested\""), "{js}");
        // Gear takes no options, so an object argument is not the sugar form.
        assert!(!js.contains("defineGear(\"objGear\""), "{js}");
        let _ = fs::remove_dir_all(dir);
    }

    // `defineAttackToken` names a token by its binding when called with no
    // argument or an object-literal budget; a string first argument is the
    // explicit form and a held budget object stays unnamed.
    #[test]
    fn binding_name_sugar_names_attack_tokens() {
        let dir = unique_tempdir("binding-name-sugar-attack-token");
        let entry = dir.join("entry.ts");
        fs::write(
            &entry,
            r#"
            export const melee = defineAttackToken({ limit: 3 });
            const heavy = defineAttackToken({ limit: 1, refreshMs: 4000 });
            export const ranged = defineAttackToken();
            const explicitToken = defineAttackToken("lobber", { limit: 1 });
            const budget = { limit: 2 };
            const held = defineAttackToken(budget);
            "#,
        )
        .unwrap();

        let js = bundle_entry(&fs::canonicalize(&entry).unwrap()).expect("bundle should succeed");
        for name in ["melee", "heavy", "ranged"] {
            assert!(
                js.contains(&format!("defineAttackToken(\"{name}\"")),
                "bundle should name `{name}` by its binding: {js}"
            );
        }
        assert!(
            js.contains("defineAttackToken(\"lobber\""),
            "explicit name stays: {js}"
        );
        for name in ["explicitToken", "held"] {
            assert!(
                !js.contains(&format!("\"{name}\"")),
                "non-qualifying call must not receive `{name}`: {js}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    // T1: `defineAttack` and `defineStance` name a handle by its direct
    // top-level binding when their one argument is an object literal; an
    // explicit name is kept, and a call anywhere else gets no name (the SDK
    // then throws the binding-name diagnostic).
    #[test]
    fn binding_name_sugar_names_attacks_and_stances() {
        let dir = unique_tempdir("binding-name-sugar-attack");
        let entry = dir.join("entry.ts");
        fs::write(
            &entry,
            r#"
            export const overhead = defineStance({ animation: "smash_windup" });
            const slam = defineAttack({ strike: { kind: 'strike', name: 'strike', arc: 90, reach: 3.5, damage: 14 }, cooldownMs: 1800, beginningStance: overhead });
            const explicitAttack = defineAttack("jab", { strike: { kind: 'strike', name: 'strike', arc: 90, reach: 2, damage: 8 }, cooldownMs: 400 });
            const explicitStance = defineStance("coil", { animation: "swipe_windup" });
            const declaration = { strike: { kind: 'strike', name: 'strike', arc: 90, reach: 1, damage: 1 }, cooldownMs: 1 };
            const held = defineAttack(declaration);
            const nested = { inline: defineAttack({ strike: { kind: 'strike', name: 'strike', arc: 90, reach: 1, damage: 1 }, cooldownMs: 1 }) };
            export const burst = defineAttackMode({ label: "BURST" });
            const explicitMode = defineAttackMode("semi", { label: "SEMI" });
            const slash = defineStrike({ arc: 100 });
            const explicitStrike = defineStrike("rising", { arc: 60 });
            "#,
        )
        .unwrap();

        let js = bundle_entry(&fs::canonicalize(&entry).unwrap()).expect("bundle should succeed");
        for (call, name) in [
            ("defineStance", "overhead"),
            ("defineAttack", "slam"),
            ("defineAttackMode", "burst"),
            ("defineAttackMode", "semi"),
            ("defineStrike", "slash"),
            ("defineStrike", "rising"),
        ] {
            assert!(
                js.contains(&format!("{call}(\"{name}\"")),
                "bundle should name `{name}` by its binding: {js}"
            );
        }
        assert!(
            js.contains("defineAttack(\"jab\""),
            "explicit name stays: {js}"
        );
        assert!(
            js.contains("defineStance(\"coil\""),
            "explicit name stays: {js}"
        );
        for name in [
            "explicitAttack",
            "explicitStance",
            "explicitMode",
            "explicitStrike",
            "held",
            "nested",
            "inline",
        ] {
            assert!(
                !js.contains(&format!("\"{name}\"")),
                "non-qualifying call must not receive `{name}`: {js}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn binding_name_sugar_leaves_non_object_first_args_explicit() {
        let dir = unique_tempdir("binding-name-sugar-defense-negative");
        let entry = dir.join("entry.ts");
        fs::write(
            &entry,
            r#"
            const SHOCK = "shockName";
            const matrix = { shield: 2 };
            const held = defineDamageType(matrix);
            const computed = defineDamageType(SHOCK, matrix, {});
            const named = defineDefenseLayer("explicitLayer");
            const nested = { layer: defineDefenseLayer() };
            function helper() {
                const inner = defineDefenseLayer();
                return inner;
            }
            const aliased = Postretro.defineDefenseLayer();
            "#,
        )
        .unwrap();

        let js = bundle_entry(&fs::canonicalize(&entry).unwrap()).expect("bundle should succeed");
        for name in ["held", "computed", "named", "nested", "inner", "aliased"] {
            assert!(
                !js.contains(&format!("\"{name}\"")),
                "non-qualifying call must not receive `{name}`: {js}"
            );
        }
        assert!(
            js.contains("\"explicitLayer\""),
            "explicit name stays: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn binding_name_sugar_uses_each_imported_modules_own_binding() {
        let dir = unique_tempdir("binding-name-sugar-import");
        let entry = dir.join("entry.ts");
        let declarations = dir.join("declarations.ts");
        fs::write(
            &declarations,
            "export const importedStore = defineStore({ xp: 0 });\n",
        )
        .unwrap();
        fs::write(
            &entry,
            "import { importedStore as localStore } from \"./declarations\"; void localStore;\n",
        )
        .unwrap();

        let js = bundle_entry(&fs::canonicalize(&entry).unwrap()).expect("bundle should succeed");
        assert!(
            js.contains("\"importedStore\""),
            "imported module should use its own binding name: {js}"
        );
        assert!(
            !js.contains("\"localStore\""),
            "importer binding must not rename the imported declaration: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prelude_bundle_does_not_apply_binding_name_sugar() {
        let dir = unique_tempdir("binding-name-sugar-prelude");
        let entry = dir.join("prelude.ts");
        fs::write(
            &entry,
            "export const preludeStore = defineStore({ xp: 0 });\n",
        )
        .unwrap();

        let js = bundle_prelude(&dir).expect("prelude bundle should succeed");
        assert!(
            !js.contains("defineStore(\"preludeStore\""),
            "prelude declarations must not receive binding-derived names: {js}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundle_dependency_report_is_canonical_unique_sorted_and_includes_entry() {
        let dir = unique_tempdir("deps");
        let entry = dir.join("entry.ts");
        let a = dir.join("a.ts");
        let z = dir.join("z.ts");

        fs::write(&a, "export const a = 1;\n").unwrap();
        fs::write(&z, "export const z = 2;\n").unwrap();
        fs::write(
            &entry,
            r#"
            import { z } from "./z";
            import { a } from "./a";
            import { a as a2 } from "./a";
            const total = z + a + a2;
            "#,
        )
        .unwrap();

        let canonical_entry = fs::canonicalize(&entry).unwrap();
        let report =
            bundle_entry_with_dependencies(&canonical_entry).expect("bundle should succeed");

        let expected = [a, entry, z]
            .into_iter()
            .map(|p| fs::canonicalize(p).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(report.dependencies, expected);

        let _ = fs::remove_dir_all(&dir);
    }
}
