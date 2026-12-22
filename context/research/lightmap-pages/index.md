# Fixed-Size Lightmap Pages — Desk Research

**Date investigated:** 2026-12-21
**Status:** Research, not a spec. No decision made. Feeds the pages `/draft-session` and its spike.

> **Read this when:** planning fixed-size pages for the lightmap and mask pools, or judging whether pages come before the seamless seam.
> **Key invariant:** the shader finds a page through a surface or block record, never by sample position. That rule decides the design.
> **Related:** [ip-check.md](ip-check.md); `context/lib/rendering_pipeline.md` §4 (Lightmap cell-block residency, Bounded lightmap pool).

---

## Findings

**Every face's chart must fit in one page.** The vertex stage fetches one block-table entry. The fragment stage only clamps and offsets. Pages keep that shape only if each vertex carries one page address. A chart that spans pages needs a per-fragment table lookup by UV, which the IP rules bar.

**Pages may need no border.** The shader already clamps to the block rect at half a texel, and charts carry 2 texels of padding. If a page takes the block's role, the same clamp stops bilinear leaks at no extra memory. The cost moves to the bake: a face larger than a page is cut, and the pieces overlap by at least the filter footprint. The compiler already cuts oversized faces.

**Page size trades wasted texels against cut faces.** Texels allocated over texels used, on the hallway fixture's 1,840 blocks, each tiled alone:

| Page edge, texels | 1-texel border | 2-texel border |
|---|---|---|
| 64 | 1.16× | 1.23× |
| 128 | 1.24× | 1.27× |
| 256 | 1.49× | 1.51× |

A page-aligned packer wastes at least this much. Stress-map blocks are smaller, and their size distribution is not recorded. Inferred: pages could also shrink the pools' 5/4 fragmentation margin.

## Bake

| Shape | How | Verdict |
|---|---|---|
| Page-aligned packer | Pack charts into page-size bins. Cut oversized charts with the existing face cut. A page takes the block's role. | Fits. At 128 texels (3.2 m) most hallway faces are cut. Each cut rebuilds face identity, BVH and draw indices. |
| Cut packed blocks into tiles | Faces straddle pages. | Barred: needs a per-fragment lookup by UV. |

Bake time is mostly ray cost, so expect little change.

## Borders, if used

Block compression wants a 4-texel overlap. Overhead: 1.13× at 64 texels, 1.06× at 128, 1.03× at 256. Pools carry one mip, so no mip or anisotropy border is needed. Direction samples nearest and needs none.

## File and records

- The hallway needs about 55,000 pages at 128 texels and 206,000 at 64.
- 128-texel pages nearly fill the 16-bit block-id range on that one map. 64-texel pages pass it. Either a wider page id or grouped pages is needed.
- A page record needs no extent.
- Pages written in cell and block order let reads merge.
- Compressing each page alone packs worse than compressing a block.

## Shader

A page-aligned packer adds no fragment cost: the page address sits in the entry the vertex stage already fetches. No verified figure exists for a dependent fetch on the 5300M. Measure it by frame time at a fixed camera, because that Mac has no timestamp queries.

## Mask pool

| Option | Effect |
|---|---|
| One page grid for both pools | Mask page index equals lightmap page index, and the mask pool is sparse. Drops the per-face mask offset and keeps the pair atomic. Simpler. |
| Separate mask paging | A second page list per block. |

## Smallest spike

1. Dump the stress map's block extents. Compute page counts and waste at 64, 128 and 256 texels with 0-, 2- and 4-texel borders.
2. Drive a free-list page model through the pool-compaction walk. Compare placement work and holds with today's shelf model. No GPU.
3. Prototype the page-size face cut in chart planning only. Count extra faces and vertices.
4. On a quiet 5300M, compare today's vertex fetch with the same plus a stand-in per-fragment fetch.

## Open for the owner

- Wider page ids or grouped pages.
- How many extra cut faces are acceptable.

## Sources

- Epic, virtual texturing settings and streaming virtual texturing docs: border 0 shows seams, border 2 removes them.
- GPU Gems 2, chapter 12; id Software, SIGGRAPH 2013 virtual texturing slides. Search excerpts only.
- An Unreal forum thread on lightmap seams under virtual texturing. Anecdotal.
- Not readable: SIGGRAPH 2008 advanced virtual texture topics.
