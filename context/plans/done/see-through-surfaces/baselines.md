# see-through-surfaces — pre-change baselines

Recorded before any engine edit, from binaries built at `f622eec8b` (engine source identical to `c611cd973`), `dev` profile, on the Windows PC (GTX 1660 Super, Vulkan). The files live in `target/see-through-baseline/`, outside git; `bin/` there keeps the three binaries, so any other map can be baselined later. If that folder is lost, rebuild the binaries at `c611cd973` and check them against these digests.

- **Compile:** `prl-build content/dev/maps/<map>.map -o <out>/<map>.prl --baked-root <out>/<map>-baked --no-tui --no-cache`, with `POSTRETRO_LIGHTMAP_REACH_VERIFY=1`. No diffuse on these maps has a texel under full alpha. `vault-test` was baked without `--baked-root`, into `baked/`.
- **Frame:** `postretro-engine --capture vault-test-water.scene.json`, built with `--features capture`, `POSTRETRO_SH_STREAMING=sync-proof`. `vault-test` has one fluid volume, lit, with only its top in view. Two runs gave the same bytes.
- **Scene:** eye (-20.32, 5.08, -69.215), yaw 0, pitch -50, fov 80, 640×360.

## Compiled maps and frame

| File | SHA-256 |
|---|---|
| `mover-closet.prl` | `60b570b8b5a688fd59be198671e93d9528ff0c25f5acea35f17ea3859ef0d110` |
| `gate-heavily-lit.prl` | `99deef6c2b170b8e52fc2d64028b273ad92ae5cb198b834fa87ba0230ffbe28e` |
| `sdf-shadow-test.prl` | `e2c4908aa8b5da5aa9738d62c3a7e1b37827ac519778f3cbad3eefeb93c9ae8b` |
| `reflection-probes-test.prl` | `1eebaa298375e652b82d183c2493ff4ae334e290bd77bc89423664ce31c3db52` |
| `emissive-volumes-demo.prl` | `79748a70ce0ef3712acb60d13f3114a8b8f47eda22a69c3b56915d9d409ac53b` |
| `shadowmask-groups-capture.prl` | `f573dc1433e03951c7c0281786b72f29c727cd4814f7b70dc6f2ebfc557b07e4` |
| `teleporters.prl` | `77be76ba53095a511b79f6c10e2c00e5d3fbfd9cc65c63802d5cc2cabf7b6f33` |
| `vault-test.prl` | `0fd8325416afeed92390d3ebcffb472262f79814cbe4db656f3907c6baa190eb` |
| `vault-test-water.png` | `65099ef9b98b273a9cb92893d6787e3941eaec331282c32775498fb0a2e57a9f` |

## Opaque sidecars

File name is the sidecar key.

| Map | Sidecar | SHA-256 |
|---|---|---|
| `mover-closet` | `03012f020651f66489228c228c65c9429868dc3871a4aa53794f2166eb32cf78.prm` | `8e7e9d1c2e870d8d4391b16e62673e168742a27efd8ed11d4040260e555d8efc` |
| `mover-closet` | `07bd993555c3bd7fe6cdaed9427d1a706f7a1fd7c641804753b6372cfa86a437.prm` | `5f12bcf0d984651dcc03f889cbb8e4b34da1f087bc21e7895385d6e734715784` |
| `mover-closet` | `531bd446d26826a2991f1ef2a39a5160e676415ba6cfc70cb6803f159ee979df.prm` | `25b211898c3a256e985f8390501886dc933f8d3c4200ee51b0537d84ee973b6e` |
| `mover-closet` | `ef7c6bd67303e342d6393fbb2aa08b1e0167be2896322bcf3deba855219c48ab.prm` | `abc0ec32546c2793bba3ac912fd8b763f57a4f0604835e004abfc29d67e75da8` |
| `mover-closet` | `f7c66c74ce477ff807e9a8a5cff5f53716d05f6df8bfc3b95031fe183a67c978.prm` | `54eb09fe12ce7410ac87bf0a4fb125664aaa2cca92c74e9b458d279ecd98edc9` |
| `reflection-probes-test` | `03012f020651f66489228c228c65c9429868dc3871a4aa53794f2166eb32cf78.prm` | `8e7e9d1c2e870d8d4391b16e62673e168742a27efd8ed11d4040260e555d8efc` |
| `reflection-probes-test` | `07bd993555c3bd7fe6cdaed9427d1a706f7a1fd7c641804753b6372cfa86a437.prm` | `5f12bcf0d984651dcc03f889cbb8e4b34da1f087bc21e7895385d6e734715784` |
| `reflection-probes-test` | `0b81c695bd8bc1746a4a015d30d64cbb3440fcc1821f594194882de2075d9670.prm` | `72e9f6131f2f8a2f195ff2f80fcd52226f9734e53b6a40bb6c50ac8a846048fc` |
| `reflection-probes-test` | `36eec601199c32a2ecde715f9bbac16734e167f6b383d6a0baff65ccf8bf6b7d.prm` | `bc7ebfa7982a0891863efc4509a1385d8bc98db23566eb146342a28a907e2ec4` |
| `reflection-probes-test` | `38688ceedfe5b6abd0fdb4d075136d4d0cfdeb9df2915dc713263ac2df04d096.prm` | `32e354cb59f1faf61ff6bcedbd3daa3f712b67aa28b786b77d82f4dee9bd2c83` |
| `reflection-probes-test` | `531bd446d26826a2991f1ef2a39a5160e676415ba6cfc70cb6803f159ee979df.prm` | `25b211898c3a256e985f8390501886dc933f8d3c4200ee51b0537d84ee973b6e` |
| `reflection-probes-test` | `850f1f6539597cb309ea4edc0bb442da8ad6ba93687c9a68367711b40fc45fbe.prm` | `6cef980f497689e8a50ee39ec94666fd38366bffd0c9f6b7d132750dda321809` |
| `reflection-probes-test` | `875908f445e060b6bbfa9382e8b73901ddd7d24904d170521bbb564068c56f0c.prm` | `61a0edfb8d97d8c54a8afb49d318e3008c8d341477aef71b6965b08be63cd8e4` |
| `reflection-probes-test` | `acf1ab07b798177dd618f5b75c53b63f97600cdfccfc5114fbf4d5b6b2e815fd.prm` | `822894fb7311905434f1c2e5a2deebbf135235e51cb4b299bd3a954e6d66dec1` |
| `reflection-probes-test` | `c0da6d6680e57845a9c99e2b419b5c30b14960b39af9d3220116b09620e4cd67.prm` | `005f336cd3b5e04c5eb9d990e678d9a32824ea296fb5f07efc034fc73e27ba22` |
| `reflection-probes-test` | `d28aabcb3f6170b3bdc023914c53ec09e47ccf74ae71a5e569b37af5b3302e1a.prm` | `af5e7d63dad156cd2141471158cfafe345526ca745c563c8d1b8e0fa1ec4b44e` |
| `reflection-probes-test` | `d3a2be2c92007f2210c62bd0bbc96ff08662fcbf76d04b87c2cecdb8fa35d0da.prm` | `f822b7e594702a3695c63bbdaf9e9a05dbb5df9098a1f956895181b86935210f` |
| `reflection-probes-test` | `d40dd5cee4bc4d76ae6661b5198f44427e7cda69dce98b92b4305044cf65c00e.prm` | `2dd15324890fb9b96bb6990d58947e7a59c7a89a8e73c59df43ffc55d1834508` |
| `reflection-probes-test` | `ef7c6bd67303e342d6393fbb2aa08b1e0167be2896322bcf3deba855219c48ab.prm` | `abc0ec32546c2793bba3ac912fd8b763f57a4f0604835e004abfc29d67e75da8` |
| `reflection-probes-test` | `f7c66c74ce477ff807e9a8a5cff5f53716d05f6df8bfc3b95031fe183a67c978.prm` | `54eb09fe12ce7410ac87bf0a4fb125664aaa2cca92c74e9b458d279ecd98edc9` |
