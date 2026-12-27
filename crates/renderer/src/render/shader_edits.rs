// Shader copies made as text: a composed WGSL source with a few of its
// statements replaced, so the source and what drivers build from it stay as
// they are.
// See: context/lib/rendering_pipeline.md §7.2, §7.3a

/// One statement of a composed source, and what its copy has instead.
pub(in crate::render) type ShaderEdit = (&'static str, &'static str);

/// `source` with `edits` made, for `copy`. Panics, at the build that composes
/// it, if `source` no longer holds an edited statement exactly once.
pub(in crate::render) fn edited<'a>(
    mut source: String,
    edits: impl IntoIterator<Item = &'a ShaderEdit>,
    copy: &str,
) -> String {
    for (statement, replacement) in edits {
        assert_eq!(
            source.matches(statement).count(),
            1,
            "{copy} edits one `{statement}`"
        );
        source = source.replace(statement, replacement);
    }
    source
}
