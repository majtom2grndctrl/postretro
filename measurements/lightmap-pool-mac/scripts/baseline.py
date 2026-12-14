import json, statistics, sys
for path in sys.argv[1:]:
    rec = json.load(open(path, encoding="utf-8"))
    rows = [r for r in rec["rows"] if r.get("phase") == "route" and not r.get("gap")]
    print(f"== {path}: {len(rows)} route rows, build {rec['header']['build']}")
    late = sum((r.get("drain") or {}).get("lightmap_late_block_frames", 0) for r in rows)
    print(f"late lightmap block-frames over the route: {late}")
    drains = [r["cpu_ns"]["lightmap_drain"] / 1e6 for r in rows if r.get("cpu_ns")]
    print(f"lightmap_drain ms: median {statistics.median(drains):.3f}, p99 {sorted(drains)[int(len(drains) * .99)]:.3f}, max {max(drains):.3f}")
    gpu = [(r.get("gpu") or {}).get("frame_us") for r in rows]
    gpu = [g for g in gpu if g is not None]
    if gpu: print(f"gpu frame us: median {statistics.median(gpu):.0f}, max {max(gpu):.0f} ({len(gpu)} rows timed)")
    for kind in ("compaction", "downward"):
        sel = [r for r in rows if (r.get("drain") or {}).get("lightmap_pool_repack") == kind]
        if not sel: continue
        ms = [r["cpu_ns"]["lightmap_drain"] / 1e6 for r in sel]
        copies = [r["drain"]["lightmap_pool_repack_copies"] for r in sel]
        g = [x for x in ((r.get("gpu") or {}).get("lightmap_drain_us") for r in sel) if x is not None]
        print(f"{kind}: {len(sel)}; drain ms {min(ms):.1f}-{max(ms):.1f} (median {statistics.median(ms):.1f}); copies {min(copies)}-{max(copies)}; gpu drain us {(f'{min(g):.0f}-{max(g):.0f}' if g else 'n/a')}")
    for r in rows:
        d = r.get("drain") or {}
        if d.get("lightmap_pool_grew") or d.get("mask_pool_grew"):
            print(f"growth at frame {r['frame']}: copied {d['lightmap_pool_growth_layers_copied']} layers; lightmap_drain {r['cpu_ns']['lightmap_drain'] / 1e6:.3f} ms, gpu drain {(r.get('gpu') or {}).get('lightmap_drain_us')} us, gpu frame {(r.get('gpu') or {}).get('frame_us')} us")
