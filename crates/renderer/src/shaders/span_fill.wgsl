// One value over many word spans of a u32 buffer in one dispatch (SH eviction zeroing).
// See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

// The target buffer, bound whole.
@group(0) @binding(0) var<storage, read_write> words: array<u32>;
// spans[0].x is the value; each later entry is (first word, word count), its
// count at most `SPAN_FILL_MAX_WORDS`. The binding covers exactly the list,
// so its length is the entry count.
@group(0) @binding(1) var<storage, read> spans: array<vec2<u32>>;

@compute @workgroup_size(64)
fn fill_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let entry = id.x + 1u;
    if (entry >= arrayLength(&spans)) {
        return;
    }
    let value = spans[0].x;
    let span = spans[entry];
    for (var word = span.x; word < span.x + span.y; word = word + 1u) {
        words[word] = value;
    }
}
