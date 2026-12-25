# Fixed-Size Lightmap Pages — IP Check

**Date investigated:** 2026-12-21
**Status:** Engineering triage, not legal advice. Companion to [index.md](index.md). A negative means "not found", never "clear".

> **Read this when:** designing page residency, page addressing or a budget two levels share.
> **Key invariant:** the resize rules in `context/lib/rendering_pipeline.md` §4 (IP constraints) already bind these pools. The rules proposed below add to them once the owner adopts them.
> **Related:** `context/plans/in-progress/E25--seamless-seam/ip-recheck.md` (*the E25 re-check*), source of R1–R4.

**Coverage is thin.** Claim 1 was read, through a fetch summariser, for US7746352, US8907969 and US9024959 only. The rest rest on abstracts or search excerpts. No assignee or class search was run. Applications under 18 months old are not visible.

---

## Families

Expiry dates are estimates.

| Family | Status | Covers |
|---|---|---|
| NVIDIA US7746352B2, deferred page faulting | Active, to about 2029-02-04 | A subset of texels is resident. A missing texel is replaced by a resident one and marked requested. A page table holds resident and requested bits. |
| NVIDIA US8681169B2, sparse texture systems | Active, to about 2032-06-02 | A usage feedback map compared with a residency map; a translation table. |
| NVIDIA US8823724, US8860743, same family | Unchecked | '743, from an excerpt: driver page-table updates, finest detail level per tile. |
| AMD US8907969B2, partially resident textures | Active, to about 2033-07-09 | Tiles mapped by detail level in virtual memory; invalid page-table entries and a failure status. |
| Intel US9024959B2, demand-paged textures | Active, to about 2031-10-19 | A sampler page miss, a tile fetch and decode, and the sample issued again. |
| Unity US11195250B2 | Active, to about 2035-10-30 | Several predictors combined into one working set that steers streaming. Already arguable in the E25 re-check. |
| Tencent US12347016 | Unchecked | From an excerpt: a virtual-to-physical page table and a tile cache. |
| 3Dlabs US6683615B1 | Expired 2021 | Prior art. |

No patent was found on page borders, or on a page budget two levels share.

Prior art, recalled and not verified: Kraus and Ertl 2002; Lefebvre, Darbon and Neyret 2004; Barrett, GDC 2008; Mittring, 2008; van Waveren, 2012; the SIGGRAPH 2012 virtual texturing course; Quake's surface cache.

## What makes these claims read

- A sampler fault or a requested bit.
- A view feedback buffer.
- A coarser or substitute texel for a missing one.
- Tile residency by detail level.
- A page table with resident and invalid entries.
- Hardware sparse residency and driver page tables.
- A working set combined from several predictors.
- Hierarchical indirection (CN114549723B, in the E25 re-check).

## Strain against R1–R4

| Rule | Strain |
|---|---|
| R3, no lookup by sample position | The largest. A shader page table indexed by UV is such a lookup. Keep page ids in a surface or block record. |
| R2, whole records | A block whose pages land in different frames breaks it. |
| R1, compiled bounds set capacity | No page-level recency or view ranking may enter. |
| R4, the guard never ranks | A shared budget must not become a priority queue. |

## Proposed rules

For owner review. None is adopted.

- **P1.** Residency follows compiled cell membership and bounds only. No feedback, fault, requested bit, distance, dwell time or recency.
- **P2.** A block installs whole. One batch copies all its pages, then repoints them. A miss follows today's miss policy, never a coarser texel.
- **P3.** Each level has one flat record from block to pages, keyed by block id. The shader reads page ids from the surface or block record. No table is indexed by UV or texel. No hierarchy.
- **P4.** Free pages are a count per pool. Two levels share only the byte budget, through the guard, which admits or refuses.
- **P5.** No page set depends on mip, distance or screen size.
- **P6.** No hardware sparse or tiled-resource API. Pages are plain texture regions written by plain copies.
- **P7.** The compiler bakes any page border. The runtime never fills one from a neighbouring page.
- **P8.** Counsel reviews any UV-keyed indirection or partial block install before a spike builds it. Counsel question 5, on Unity '250, extends to these families (asked in the reflection-probe check, widened in the E25 re-check).

## Open

- Read the full claims of US8681169, US8860743, US11195250 and US12347016.
- Check the status of US8823724 and US8860743.
- Search for lightmap-specific patents.
- Check NVIDIA US8633927B2 against lightmap texels. Open since the E25 re-check; expires about 2027-06-08.

## Sources

- Google Patents: US7746352, US8681169B2, US8907969B2, US9024959B2, US6683615B1, US11195250B2.
- USPTO PDFs: US8860743, US8823724, US12347016.
- van Waveren, *Software Virtual Textures*; SIGGRAPH 2012 virtual texturing course; arXiv 1005.3163.
