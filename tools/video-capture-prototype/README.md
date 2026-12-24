# Video capture prototype

A throwaway patch that recorded a rocket launch off-screen, on Windows, 2026-12-24. Kept as input for a brief on a permanent feature. Not for `main`.

## How it works

`TMP_VIDEO_OUT=<file.mp4>` turns it on. Then:

- **Clock.** Each frame advances the frame clock by exactly `1 / TMP_VIDEO_HZ`, whatever it cost to draw. Playback is smooth however slow the machine is.
- **Input.** The frame loop injects a script: press `5` at 0.5 s, turn once by `TMP_VIDEO_DX`/`DY`, then fire at `TMP_VIDEO_FIRE`.
- **Camera.** The player's eye, or with `TMP_VIDEO_SIDE` a free camera offset from it. The free camera hides the first-person weapon.
- **Frames.** The renderer copies the swapchain texture to a buffer just before present, waits for it, and pipes raw pixels to `ffmpeg` (which must be on `PATH`).
- **Window.** 1600×900, borderless, placed off-screen, never focused, no cursor grab, no audio device.
- **Exit.** The engine closes itself at `TMP_VIDEO_TO`.

| Variable | Default | Meaning |
|---|---|---|
| `TMP_VIDEO_HZ` | 60 | Frames simulated per second. The file always plays at 60, so 240 is quarter speed |
| `TMP_VIDEO_FROM`, `TMP_VIDEO_TO` | 2, 7 | Recorded span, seconds of play |
| `TMP_VIDEO_FIRE`, `TMP_VIDEO_SHOTS` | 3, 1 | First shot, and how many, 0.9 s apart |
| `TMP_VIDEO_DX`, `TMP_VIDEO_DY` | 0 | One mouse move on the first frame |
| `TMP_VIDEO_SIDE` | unset | Free camera |
| `TMP_SIDE_F`, `_R`, `_U`, `_YAW` | 8, 6, 0.3, 90 | Its offset forward, right and up in metres, and its turn in degrees |

`take.ps1` records one take.

## What a permanent version has to solve

- **Windows only.** The off-screen window uses a Windows API with no `cfg`, so this does not build elsewhere.
- **Hard-coded input.** Slot `5` and left mouse are in the engine. A real version needs a script format.
- **Environment variables and global state** reach the frame loop, window, audio, cursor and renderer.
- **One blocking readback a frame.** It allocates a buffer and stalls the GPU each time. Fine offline, useless for live capture.
- **Panics on any failure**, a missing `ffmpeg` included.
- **No sound, and no test.**
- **It needs a window and a swapchain.** Static `--capture` needs neither, but it excludes the first-person weapon.
- **Runs start from a level load**, so recording waits for loading and settling. The spans above allow for it by hand.