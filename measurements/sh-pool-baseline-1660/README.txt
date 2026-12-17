SH pool Task 3 baseline, GTX 1660 SUPER

Adapter: NVIDIA GeForce GTX 1660 SUPER (Vulkan, discrete)
Driver: NVIDIA 621.47
CPU: i5-9400F, 6 cores / 6 threads, 16 GB RAM
Settings: release build with dev-tools, CPU and GPU timing on, no-vsync, route hold 60 frames
Commit run: 6541dff13
Maps: glossy = stress-warren-mini-glossy, campaign = campaign-test, showcase = the adjacent game project's showcase map

Durations (all exit 0)
  glossy far-point     765 s
  glossy smoothed     1492 s
  campaign far-point   461 s
  campaign smoothed    726 s
  showcase far-point   515 s
  showcase smoothed    754 s

Load notes
  The owner paused after campaign-smoothed and used the computer before the two showcase runs.
  No measured run was active during the pause.
  Discord was open during the showcase runs.

Teleport burst route (route-teleport.txt, stages-teleport-<1-3>.txt)
  3718 poses, 3 cuts. Exit 0 for all three replays (26 s, 25 s, 25 s). Engine built at 6541dff13.
  Run right after the owner recorded the route. Discord not running.
  Run 1 has two long render stalls (601 ms at frame 580, 312 ms at frame 908); runs 2 and 3 peak under 14 ms. Cause not investigated.
  All three runs install every SH cluster during the initial hold (about 95 clusters) and evict none. No SH install or eviction work happens on the route itself.

Synthetic burst route (route-burst.txt, stages-burst-<1-3>.txt)
  Showcase bake id51 matches the route. 6000 poses, 4 cuts. Exit 0 for all three replays (59 s, 57 s, 58 s). Engine built at 6541dff13.
  Discord not running; CPU load 8% before the first run. Game profile unchanged by the replays.
  Each run evicts and installs 323 SH clusters on the route. Worst render_sh_drain frame: 268, 253 and 213 ms.

Burst route at Task 4 (stages-burst-t4-<1-3>.txt)
  Engine built at 0d4f7f1bb (release, dev-tools); reducer from the same commit. Same showcase PRL and route-burst.txt as the 6541dff13 runs.
  Exit 0 for all three replays (59 s, 58 s, 58 s). Discord not running; CPU load 8% before the first run. Game profile unchanged by the replays.
  146-cluster eviction frame, render_sh_drain: 141, 143 and 140 ms (baseline 268, 253 and 213 ms).

Burst route at Task 5 (stages-burst-t5-<1-3>.txt)
  Engine built at 678515c22 (release, dev-tools); reducer from the same commit. Same showcase PRL and route-burst.txt as before.
  Exit 0 for all three replays (60 s, 58 s, 58 s). Discord not running; CPU load 3% before the first run. Game profile unchanged by the replays.
  No StreamFailed, ERROR or panic lines. 5 WARN lines per log, the same count as the Task 4 runs.
  Worst render_sh_drain frame (146-cluster eviction): 133, 133 and 131 ms (Task 4: 141, 143, 140 ms). That frame stages nothing.

Burst route at 39bb053cb, the Task 5 follow-up (stages-burst-t5b-<1-3>.txt)
  Engine built at 39bb053cb (release, dev-tools); reducer from the same commit. Same showcase PRL and route-burst.txt as before.
  Exit 0 for all three replays (63 s, 62 s, 62 s). No StreamFailed, ERROR or panic lines. 5 WARN lines per log. Game profile unchanged by the replays.
  Runs were held until the owner closed a game; CPU load about 10% before the first run.
  Worst render_sh_drain frame (146-cluster eviction): 85, 85 and 84 ms (Task 5: 133, 133 and 131 ms).

Task 7 stream replay (stages-t7-<name>.txt)
  Engine built at b8947e54d (release, dev-tools); reducer from the same commit. Same PRLs and route files as the Task 3 and burst runs.
  Order: burst x3, glossy far-point, showcase far-point, glossy smoothed, showcase smoothed, campaign far-point, campaign smoothed. All nine exit 0.
  Seconds: 60, 57, 57, 726, 506, 1402, 704, 463, 701.
  No StreamFailed, ERROR or panic lines. WARN counts per log: 5 (burst, showcase), 76-77 (glossy, campaign).
  No engine, cargo or game process running before any run; CPU 4-7% before each, except 27% before burst-1.
  Game profile unchanged by the runs.

Task 7a step 5 (stages-t7a-burst-<1-3>.txt, clear-cost-t7a.txt, eviction-split-t7a.txt)
  Engine and clear-cost test built at b7870b28e (release, dev-tools); reducer from the same commit. Same showcase PRL and route-burst.txt.
  Clear test passed with POSTRETRO_REQUIRE_GPU=1. All three replays exit 0 (62 s each), no StreamFailed, ERROR or panic lines, 5 WARN per log.
  No engine, cargo or game process running before any run; CPU 8%, 11%, 12%. Game profile unchanged by the runs.
  The eviction frames carry no sh_upload GPU time in the record, so the fill pass's GPU cost on those frames is not measured here.
