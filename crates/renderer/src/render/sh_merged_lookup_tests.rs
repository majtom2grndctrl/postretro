// The shared SH lookup over merged probe nodes, run on the GPU against the
// per-probe reconstruction it shortcuts.
// See: context/lib/rendering_pipeline.md §4 · context/lib/testing_guide.md §3 (GPU tests)

use postretro_level_format::sh_reconstruct::{
    MAX_NODE_SCALE, node_corner_coord, node_l1_corner_weight, node_probe_edge,
};
use postretro_render_cpu::sh_compose::u16_slice_to_bytes;
use postretro_render_cpu::sh_depth_tiles::DepthTileGridWords;
use postretro_render_cpu::sh_volume::{ShGridInfoParams, build_grid_info_bytes, f32_to_f16_bits};
use wgpu::util::DeviceExt;

use crate::render::gpu_test_harness::{GpuCtx, gpu_or_skip, wgsl_function, wgsl_item};

const SH_SAMPLE: &str = include_str!("../shaders/sh_sample.wgsl");
const SH_INDIRECTION: &str = include_str!("../shaders/sh_indirection.wgsl");
const FORWARD: &str = include_str!("../shaders/forward.wgsl");

/// The shader's `SH_WEIGHT_EPSILON`.
const WEIGHT_EPSILON: f32 = 1.0e-5;

/// Run `source`'s `main` once per invocation over `resources` (bindings 0..)
/// and read back the `out_words` words each writes to the last binding.
fn run(
    ctx: &GpuCtx,
    source: String,
    resources: &[wgpu::BindingResource<'_>],
    invocations: usize,
    out_words: usize,
) -> Vec<u32> {
    let device = &ctx.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("merged lookup harness"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("merged lookup harness"),
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let size = (invocations * out_words * 4) as u64;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("merged lookup results"),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let output = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
    let readback = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
    let entries: Vec<_> = resources
        .iter()
        .cloned()
        .chain([output.as_entire_binding()])
        .enumerate()
        .map(|(binding, resource)| wgpu::BindGroupEntry {
            binding: binding as u32,
            resource,
        })
        .collect();
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(invocations as u32, 1, 1);
    }
    encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
    ctx.queue.submit([encoder.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("harness readback");
    let mapped = slice
        .get_mapped_range()
        .expect("buffer mapped for readback");
    mapped
        .as_chunks::<4>()
        .0
        .iter()
        .map(|word| u32::from_ne_bytes(*word))
        .collect()
}

fn storage(ctx: &GpuCtx, words: impl IntoIterator<Item = u32>) -> wgpu::Buffer {
    let bytes: Vec<u8> = words.into_iter().flat_map(u32::to_ne_bytes).collect();
    ctx.device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("merged lookup input"),
            contents: &bytes,
            usage: wgpu::BufferUsages::STORAGE,
        })
}

/// One merged node filling its lattice, with some probes invalid. An L1 node
/// corner is stored absent (alpha 0) when its probe is invalid; an L2 node stores
/// one tile, corner 0's here.
struct Node {
    scale: u8,
    level: u32,
    /// The direct atlas has no alpha, as an uncomposed BC6H base does: its
    /// absent corners read as present and black.
    direct_opaque: bool,
    invalid: Vec<[u32; 3]>,
}

/// A lookup's cell and place in it.
#[derive(Clone, Copy, Debug)]
struct Lookup {
    cell: [u32; 3],
    fraction: [f32; 3],
    /// Weigh by the hard backface term of a +Y receiver.
    facing_up: bool,
}

const FIRST_SLOT: u32 = 3;
const TILES_PER_ROW: u32 = 4;
const TILES_PER_LAYER: u32 = 8;
const STRIDE: u32 = 6;

impl Node {
    fn edge(&self) -> u32 {
        node_probe_edge(self.scale).unwrap()
    }

    fn valid(&self, probe: [u32; 3]) -> bool {
        !self.invalid.contains(&probe)
    }

    fn corner_present(&self, corner: u8) -> bool {
        self.level == 2 || self.valid(node_corner_coord([0; 3], self.scale, corner).unwrap())
    }

    /// Whether `atlas` (0 indirect, 1 direct) reports `corner` as stored.
    fn reads_present(&self, corner: u8, atlas: u32) -> bool {
        self.corner_present(corner) || (atlas == 1 && self.direct_opaque)
    }

    /// Corner `corner`'s stored colour, distinct per corner, channel and atlas.
    fn colour(&self, corner: u8, atlas: u32) -> [f32; 3] {
        if !self.corner_present(corner) {
            return [0.0; 3];
        }
        let base = 0.25 + f32::from(corner) * 0.5 + atlas as f32 * 8.0;
        [
            base,
            4.0 / base.max(0.5),
            if corner & 1 == 0 { 0.0 } else { 2.0 },
        ]
    }

    /// The shipped definition: each weighted probe reconstructs from the
    /// present corners alone, renormalized, then the probes blend.
    fn reference(&self, lookup: Lookup, atlas: u32) -> [f32; 3] {
        let mut sum = [0.0f32; 3];
        let mut weight_sum = 0.0;
        for c in 0..8u32 {
            let offset = [c & 1, (c >> 1) & 1, c >> 2];
            let probe: [u32; 3] = std::array::from_fn(|axis| lookup.cell[axis] + offset[axis]);
            if !self.valid(probe) {
                continue;
            }
            let mut weight: f32 = (0..3)
                .map(|axis| match offset[axis] {
                    0 => 1.0 - lookup.fraction[axis],
                    _ => lookup.fraction[axis],
                })
                .product();
            if lookup.facing_up {
                weight *= (offset[1] as f32 - lookup.fraction[1]).max(0.0);
            }
            let (mut colour, mut share) = ([0.0f32; 3], 0.0);
            for corner in (0..8u8).filter(|&corner| self.reads_present(corner, atlas)) {
                let w = match self.level {
                    1 => node_l1_corner_weight(probe, corner, self.scale).unwrap(),
                    _ => f32::from(u8::from(corner == 0)),
                };
                share += w;
                for (total, value) in colour.iter_mut().zip(self.colour(corner, atlas)) {
                    *total += w * value;
                }
            }
            if weight <= 0.0 || share < WEIGHT_EPSILON {
                continue;
            }
            for (total, value) in sum.iter_mut().zip(colour) {
                *total += weight * value / share;
            }
            weight_sum += weight;
        }
        if weight_sum < WEIGHT_EPSILON {
            return [0.0; 3];
        }
        sum.map(|value| value / weight_sum)
    }

    /// `[indirect, direct, pair a]` per lookup, from the shipped shader.
    fn sample(&self, ctx: &GpuCtx, lookups: &[Lookup]) -> Vec<[[f32; 3]; 3]> {
        let edge = self.edge();
        let word = (FIRST_SLOT << 5) | (u32::from(self.scale) << 3) | 4 | self.level;
        let mut moments = Vec::new();
        for z in 0..edge {
            for y in 0..edge {
                for x in 0..edge {
                    let word = if self.valid([x, y, z]) { word } else { 0 };
                    moments.extend([0, 0, word as u16, (word >> 16) as u16]);
                }
            }
        }
        let texture = |label, size: [u32; 3], dimension, format, texels: &[u16]| {
            ctx.device
                .create_texture_with_data(
                    &ctx.queue,
                    &wgpu::TextureDescriptor {
                        label: Some(label),
                        size: wgpu::Extent3d {
                            width: size[0],
                            height: size[1],
                            depth_or_array_layers: size[2],
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension,
                        format,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &u16_slice_to_bytes(texels),
                )
                .create_view(&wgpu::TextureViewDescriptor {
                    dimension: (label == "atlas").then_some(wgpu::TextureViewDimension::D2Array),
                    ..Default::default()
                })
        };
        let (width, height) = (
            TILES_PER_ROW * STRIDE,
            TILES_PER_LAYER / TILES_PER_ROW * STRIDE,
        );
        let atlas = |which: u32| {
            let mut texels = Vec::new();
            for layer in 0..2 {
                for y in 0..height {
                    for x in 0..width {
                        let slot =
                            layer * TILES_PER_LAYER + y / STRIDE * TILES_PER_ROW + x / STRIDE;
                        // Tiles outside the node would show as a huge value.
                        let texel = match slot.checked_sub(FIRST_SLOT) {
                            Some(corner @ 0..8) => {
                                let corner = corner as u8;
                                let [r, g, b] = self.colour(corner, which);
                                let present = self.reads_present(corner, which);
                                [r, g, b, f32::from(u8::from(present))]
                            }
                            _ => [9000.0, 9000.0, 9000.0, 1.0],
                        };
                        texels.extend(texel.map(f32_to_f16_bits));
                    }
                }
            }
            let format = wgpu::TextureFormat::Rgba16Float;
            texture(
                "atlas",
                [width, height, 2],
                wgpu::TextureDimension::D2,
                format,
                &texels,
            )
        };
        let (indirect, direct) = (atlas(0), atlas(1));
        let moments = texture(
            "moments",
            [edge; 3],
            wgpu::TextureDimension::D3,
            wgpu::TextureFormat::Rgba16Uint,
            &moments,
        );
        let tiles = texture(
            "depth tiles",
            [1; 3],
            wgpu::TextureDimension::D2,
            wgpu::TextureFormat::Rg16Float,
            &[0, 0],
        );
        let grid = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sh_grid"),
                contents: &build_grid_info_bytes(ShGridInfoParams {
                    grid_origin: [0.0; 3],
                    cell_size: [1.0; 3],
                    grid_dimensions: [edge; 3],
                    atlas_dimensions: [width, height],
                    tile_dimension: STRIDE,
                    tile_border: 1,
                    atlas_tiles_per_row: TILES_PER_ROW,
                    physical_tile_stride: STRIDE,
                    tiles_per_layer: TILES_PER_LAYER,
                    atlas_layer_count: 2,
                    present: true,
                    probe_occlusion_enabled: false,
                    depth_tiles: DepthTileGridWords::for_layout(None),
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let queries = storage(
            ctx,
            lookups.iter().flat_map(|lookup| {
                let [x, y, z] = lookup.cell;
                let [fx, fy, fz] = lookup.fraction.map(f32::to_bits);
                [x, y, z, u32::from(lookup.facing_up), fx, fy, fz, 0]
            }),
        );
        let source = format!(
            "{}\n{SH_INDIRECTION}\n{SH_SAMPLE}\n{}",
            wgsl_item(FORWARD, "struct ShGridInfo {"),
            r#"
@group(0) @binding(0) var<uniform> sh_grid: ShGridInfo;
@group(0) @binding(1) var sh_total_atlas: texture_2d_array<f32>;
@group(0) @binding(2) var direct: texture_2d_array<f32>;
@group(0) @binding(3) var sh_depth_moments: texture_3d<u32>;
@group(0) @binding(4) var sh_depth_tiles: texture_2d<f32>;
@group(0) @binding(5) var sh_atlas_sampler: sampler;
@group(0) @binding(6) var<storage, read> queries: array<u32>;
@group(0) @binding(7) var<storage, read_write> output: array<u32>;

fn put(at: u32, value: vec3<f32>) {
    output[at] = bitcast<u32>(value.x);
    output[at + 1u] = bitcast<u32>(value.y);
    output[at + 2u] = bitcast<u32>(value.z);
}

@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let q = id.x * 8u;
    let gi = vec3<u32>(queries[q], queries[q + 1u], queries[q + 2u]);
    let mode = select(SH_BACKFACE_NONE, SH_BACKFACE_HARD, queries[q + 3u] != 0u);
    let gfrac = bitcast<vec3<f32>>(vec3<u32>(queries[q + 4u], queries[q + 5u], queries[q + 6u]));
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let world = vec3<f32>(gi) + gfrac;
    let both = sample_sh_indirect_direct_corners(direct, gi, gfrac, world, up, up, mode, false);
    let single = sample_sh_indirect_corners_depth_aware(gi, gfrac, world, up, up, mode, false);
    put(id.x * 9u, both.a);
    put(id.x * 9u + 3u, both.b);
    put(id.x * 9u + 6u, single);
}
"#
        );
        let words = run(
            ctx,
            source,
            &[
                grid.as_entire_binding(),
                wgpu::BindingResource::TextureView(&indirect),
                wgpu::BindingResource::TextureView(&direct),
                wgpu::BindingResource::TextureView(&moments),
                wgpu::BindingResource::TextureView(&tiles),
                wgpu::BindingResource::Sampler(&sampler),
                queries.as_entire_binding(),
            ],
            lookups.len(),
            9,
        );
        let colours = words.as_chunks::<3>().0.iter();
        let colours: Vec<_> = colours.map(|c| c.map(f32::from_bits)).collect();
        colours.as_chunks::<3>().0.to_vec()
    }
}

/// A merged node's lookup is its per-probe reconstruction, whichever corners the
/// node stores and whichever probes of the cell are valid.
#[test]
fn a_merged_node_reads_as_its_per_probe_reconstruction() {
    let Some(ctx) = gpu_or_skip("a_merged_node_reads_as_its_per_probe_reconstruction") else {
        return;
    };
    for scale in 0..=MAX_NODE_SCALE {
        let last = node_probe_edge(scale).unwrap() - 1;
        let floor = |rows: u32| {
            (0..=last)
                .flat_map(move |x| (0..=last).flat_map(move |z| (0..rows).map(move |y| [x, y, z])))
        };
        let corners = |keep: &[u8]| -> Vec<[u32; 3]> {
            (0..8u8)
                .filter(|corner| !keep.contains(corner))
                .map(|corner| node_corner_coord([0; 3], scale, corner).unwrap())
                .collect()
        };
        let nodes = [
            ("every probe valid", Vec::new()),
            ("one corner absent", corners(&[1, 2, 3, 4, 5, 6, 7])),
            (
                "two corners absent on one edge",
                corners(&[2, 3, 4, 5, 6, 7]),
            ),
            ("only the far corner present", corners(&[7])),
            ("lower row in solid", floor(1).collect()),
            ("cell's first probe invalid", vec![[1, 1, 1]]),
        ];
        let mut lookups = Vec::new();
        for cell in [
            [0, 0, 0],
            [1, 0, 0],
            [1, 1, 1],
            [last - 1; 3],
            [last - 1, 0, 1],
        ] {
            for fraction in [[0.5, 0.25, 0.125], [0.001, 0.5, 0.001], [0.75, 0.875, 0.5]] {
                for facing_up in [false, true] {
                    lookups.push(Lookup {
                        cell,
                        fraction,
                        facing_up,
                    });
                }
            }
        }
        let kinds = [(1, false), (1, true), (2, false)];
        for ((label, invalid), (level, direct_opaque)) in
            nodes.iter().flat_map(|node| kinds.map(|kind| (node, kind)))
        {
            let node = Node {
                scale,
                level,
                direct_opaque,
                invalid: invalid.clone(),
            };
            for (lookup, got) in lookups.iter().zip(node.sample(&ctx, &lookups)) {
                let expected = [0, 1, 0].map(|atlas| node.reference(*lookup, atlas));
                for (got, expected) in got.as_flattened().iter().zip(expected.as_flattened()) {
                    assert!(
                        (got - expected).abs() <= 2.0e-3 * expected.max(1.0),
                        "L{level}, opaque direct {direct_opaque}, scale {scale}, {label}, {lookup:?}: shader {got}, per probe {expected}"
                    );
                }
            }
        }
    }
}

/// The float-guided divide is exact at every row and layer edge, up to the
/// largest slot a probe word can name and a quotient of 2^16, past any texture
/// extent.
#[test]
fn slot_division_is_exact_across_the_slot_range() {
    let Some(ctx) = gpu_or_skip("slot_division_is_exact_across_the_slot_range") else {
        return;
    };
    let max = super::SH_INDIRECTION_MAX_SLOT;
    let mut pairs = Vec::new();
    for divisor in [1u32, 2, 3, 7, 341, 1024, 1365, 116_281, 1_863_225] {
        let top = (max / divisor).min(1 << 16);
        for multiple in [1, 2, 3, 97, top / 2, top] {
            let edge = multiple.min(top) * divisor;
            pairs.extend([edge - 1, edge, (edge + 1).min(max)].map(|value| (value, divisor)));
        }
    }
    pairs.push((max, 1_863_225));
    let source = format!(
        "{}\n{}",
        wgsl_function(SH_SAMPLE, "sh_slot_div_rem"),
        r#"
@group(0) @binding(0) var<storage, read> input: array<vec2<u32>>;
@group(0) @binding(1) var<storage, read_write> output: array<vec2<u32>>;
@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    output[id.x] = sh_slot_div_rem(input[id.x].x, input[id.x].y);
}
"#
    );
    let input = storage(&ctx, pairs.iter().flat_map(|&(v, d)| [v, d]));
    let results = run(&ctx, source, &[input.as_entire_binding()], pairs.len(), 2);
    for (&(value, divisor), result) in pairs.iter().zip(results.as_chunks::<2>().0) {
        assert_eq!(
            *result,
            [value / divisor, value % divisor],
            "{value} / {divisor}"
        );
    }
}
