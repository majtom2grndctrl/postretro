// Source-derived gate: no wait for the GPU outside tests gives wgpu a time limit. wgpu's wait reads the fence, then looks whether the queue is empty, and panics where another thread's poll emptied it in between. A wait without a limit returns with its work already done, so it never meets that; the panic also loses every callback the poll had gathered, a staging map's among them.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads)

use super::scanner::{Source, expression_attrs, item_attrs, load_sources, test_only};
use proc_macro2::{TokenStream, TokenTree};
use std::path::Path;
use syn::visit::{self, Visit};

struct Gate<'a> {
    path: &'a str,
    found: Vec<String>,
}

impl Gate<'_> {
    fn report(&mut self, span: proc_macro2::Span) {
        let start = span.start();
        let at = format!("{}:{}:{}", self.path, start.line, start.column);
        self.found.push(at);
    }

    /// `Wait { .. }` in a macro's tokens, by its `timeout`.
    fn tokens(&mut self, stream: TokenStream) {
        let mut wait = None;
        for token in stream {
            let after = wait.take();
            match token {
                TokenTree::Group(group) => {
                    if let Some(span) = after
                        && group.delimiter() == proc_macro2::Delimiter::Brace
                        && !group.stream().to_string().contains("timeout : None")
                    {
                        self.report(span);
                    }
                    self.tokens(group.stream());
                }
                TokenTree::Ident(ident) if ident == "Wait" => wait = Some(ident.span()),
                _ => {}
            }
        }
    }
}

impl<'ast> Visit<'ast> for Gate<'_> {
    fn visit_item(&mut self, item: &'ast syn::Item) {
        if !test_only(item_attrs(item)) {
            visit::visit_item(self, item);
        }
    }
    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if !test_only(&item.attrs) {
            visit::visit_impl_item_fn(self, item);
        }
    }
    fn visit_expr(&mut self, expr: &'ast syn::Expr) {
        if !test_only(expression_attrs(expr)) {
            visit::visit_expr(self, expr);
        }
    }
    fn visit_expr_struct(&mut self, made: &'ast syn::ExprStruct) {
        let last = made.path.segments.last().unwrap();
        let timeout = made.fields.iter().find(
            |field| matches!(&field.member, syn::Member::Named(member) if member == "timeout"),
        );
        let unlimited = timeout.is_some_and(
            |field| matches!(&field.expr, syn::Expr::Path(none) if none.path.is_ident("None")),
        );
        if last.ident == "Wait" && !unlimited {
            self.report(last.ident.span());
        }
        visit::visit_expr_struct(self, made);
    }
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        self.tokens(mac.tokens.clone());
    }
}

fn timed_waits(sources: &[Source]) -> Vec<String> {
    let mut found = Vec::new();
    for source in sources {
        let mut gate = Gate {
            path: &source.path,
            found: Vec::new(),
        };
        gate.visit_file(&source.syntax);
        found.extend(gate.found);
    }
    found
}

#[test]
fn no_wait_for_the_gpu_has_a_time_limit() {
    let sources = load_sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
    let found = timed_waits(&sources);
    assert!(
        found.is_empty(),
        "wgpu panics in a wait with a time limit once another thread's poll empties the queue; \
         poll with `gpu_wait::wait_for_gpu` instead:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_gate_finds_a_limit_however_it_is_spelled_and_leaves_the_rest() {
    let source = r#"
        fn limited(device: &GpuDevice, timeout: Option<Duration>, wait: PollType) {
            device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(left) });
            device.poll(Asked::Wait { submission_index: None, timeout });
            device.poll(PollType::Wait { submission_index: None, ..other });
            check!(device.poll(PollType::Wait { submission_index: None, timeout: Some(left) }));
        }
        fn unlimited(device: &GpuDevice) {
            device.poll(wgpu::PollType::Wait { submission_index: Some(index), timeout: None });
            check!(device.poll(PollType::Wait { submission_index: None, timeout: None }));
            device.poll(wgpu::PollType::wait_indefinitely());
            device.poll(wgpu::PollType::Poll);
        }
        #[cfg(test)]
        fn tested(device: &GpuDevice) {
            device.poll(PollType::Wait { submission_index: None, timeout: Some(left) });
        }
    "#;
    let found = timed_waits(&[Source {
        path: "f.rs".into(),
        syntax: syn::parse_file(source).unwrap(),
    }]);
    let lines: Vec<_> = found.iter().map(|at| at.split(':').nth(1)).collect();
    assert_eq!(lines, [Some("3"), Some("4"), Some("5"), Some("6")]);
}
