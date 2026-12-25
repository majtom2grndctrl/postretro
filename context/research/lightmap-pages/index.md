# Fixed-Size Lightmap Pages — Desk Research

**Date investigated:** 2026-12-21, measured 2026-12-24
**Status:** Research, not a spec. Pages are set aside (owner, 2026-12-24): the pools stay packed and no spike is planned. *Verdict* says why, *What would reopen this* says when to look again.

> **Read this when:** planning fixed-size pages for the lightmap and mask pools, or resizing those pools.
> **Key invariant:** the shader finds a page through a surface or block record, never by sample position. That rule decides the design.
> **Related:** [ip-check.md](ip-check.md); `context/lib/rendering_pipeline.md` §4 (Lightmap cell-block residency, Bounded lightmap pool).

---

## Verdict

Pages were proposed to spare the seamless seam from resizing packed pools, and to end the holds that stop lightmap installs. Neither reason holds up for the seam.

- **Pages do not remove the resizes.** That needs both levels to share one pool. `E25--seamless-seam/research.md` §8 rejects sharing: it reverses per-load pool ownership and widens the Unity '250 exposure. Proposed rule P4 bars it too. With a pool per level, a page pool still copies into a new texture array to change size, since an array cannot be resized in place.
- **Packing does not cause a resize's hold.** The lightmap hold covers repacks and growths (`done/streaming-frame-bounds--lightmap-pool`), but its reasons are a repack's: blocks move inside one pool, and a worker reads that pool in place. A resize copies into a second generation. SH's growth does the same and keeps installing, by writing both generations until the swap (`done/streaming-frame-bounds--sh-pool`).
- **No page size is cheap.** Small pages multiply faces, large ones waste memory (*Measured cost*).

Pages would still end the holds of repack and compaction in ordinary play. Those draw late surfaces, not hitches.

## Measured cost

Computed 2026-12-24 from baked maps, with no build. Page memory: each id-22 block tiled alone, page texels over block texels, no border. Faces: each face's chart extent rebuilt from its vertices' lightmap UVs, then cut on a grid with 2 texels of padding a side and 2 of overlap. Estimates: a page-aligned packer and the real face cut would differ a little, and nothing here times the extra faces.

| Map | 64: faces, memory | 128 | 256 | 512 |
|---|---|---|---|---|
| `stress-warren-hallway-inspection`, 10,457 faces | 20.8×, 1.12× | 5.9×, 1.23× | 2.1×, 1.44× | 1.3×, 2.02× |
| `stress-warren-mini-glossy`, 1,714 | 35.5×, 1.10× | 10.1×, 1.22× | 3.4×, 1.42× | 1.6×, 1.94× |
| `campaign-test`, 772 | 17.4×, 1.08× | 5.5×, 1.19× | 2.2×, 1.39× | 1.2×, 1.96× |
| `reflection-lake-test`, 458 | 3.3×, 1.39× | 1.7×, 1.95× | 1.1×, 3.36× | 1.0×, 9.14× |

- The hallway needs about 48,000 pages at 128 texels and 176,000 at 64. Block ids are 16-bit and stop at 65,535.
- Maps of small cells fare worst, since a block takes at least one page. `stress-pool-compaction` holds 1,663 blocks in about 3.4 layers, so it needs at least 1.9× its texels at 128 and 7.6× at 256.
- Of the hallway's chart texels, 98% sit in charts too big for a 128-texel page, and 83% for a 256.

## Findings

**Every face's chart must fit in one page.** The vertex stage fetches one block-table entry. The fragment stage only clamps and offsets. Pages keep that shape only if each vertex carries one page address. A chart that spans pages needs a per-fragment table lookup by UV, which the IP rules bar.

**Pages may need no border.** The shader already clamps to the block rect at half a texel, and charts carry 2 texels of padding. If a page takes the block's role, the same clamp stops bilinear leaks at no extra memory. The cost moves to the bake: a face larger than a page is cut, and the pieces overlap by at least the filter footprint. The compiler already cuts oversized faces.

**Page size trades wasted texels against cut faces.** *Measured cost* has both. A border adds to the memory: on the hallway at 128 texels, 1 texel takes it to 1.24× and 2 texels to 1.27×. Pages could also shrink the part of the pools' 5/4 margin that covers fragmentation. The rest holds drawn demand the bound does not model, and band blocks.

## Bake

| Shape | How | Verdict |
|---|---|---|
| Page-aligned packer | Pack charts into page-size bins. Cut oversized charts with the existing face cut. A page takes the block's role. | Fits. At 128 texels (3.2 m) most hallway faces are cut. Each cut rebuilds face identity, BVH and draw indices. |
| Cut packed blocks into tiles | Faces straddle pages. | Barred: needs a per-fragment lookup by UV. |

Bake time is mostly ray cost, so expect little change.

## Borders, if used

Block compression wants a 4-texel overlap. Overhead: 1.13× at 64 texels, 1.06× at 128, 1.03× at 256. Pools carry one mip, so no mip or anisotropy border is needed. Direction samples nearest and needs none.

## File and records

- 128-texel pages take most of the 16-bit block-id range on the hallway alone, and 64-texel pages pass it. Either a wider page id or grouped pages is needed.
- A page record needs no lightmap extent. Mask plane B's smaller rect still needs its own.
- Pages written in cell and block order let reads merge.
- Compressing each page alone packs worse than compressing a block.

## Shader

A page-aligned packer changes neither shader stage: the page address sits in the entry the vertex stage already fetches, and the fragment stage clamps to its rect as today. A per-fragment table lookup is out: rules R3, P3 and P8 bar one keyed by UV, and the forward fragment stage has no free storage buffer or sampled texture. So no allowed design needs a GPU timing of that fetch.

## Mask pool

| Option | Effect |
|---|---|
| One page grid for both pools | Mask page index equals lightmap page index. Drops the per-face mask offset and keeps the pair atomic. It brings back the all-zero mask planes the bounded pool stopped storing. |
| Separate mask paging | A second page list per block. |

## What would reopen this

- Late surfaces from repack or compaction holds that play shows and packing cannot fix.
- A pool two levels may share, after a new IP check.

Work left if it reopens:

1. A free-list pool model against the packed one on the completed-reads camera walk (`session/lightmap_residency/walk_measurement/`), with `stress-pool-compaction` baked. No GPU.
2. The frame cost of the extra faces on the 5300M.
3. Owner choices: wider page ids or grouped pages, how many cut faces are acceptable, and rules P1–P8 (`ip-check.md`), none adopted.

## Sources

- Epic, virtual texturing settings and streaming virtual texturing docs: border 0 shows seams, border 2 removes them.
- GPU Gems 2, chapter 12; id Software, SIGGRAPH 2013 virtual texturing slides. Search excerpts only.
- An Unreal forum thread on lightmap seams under virtual texturing. Anecdotal.
- Not readable: SIGGRAPH 2008 advanced virtual texture topics.
