#!/bin/bash
set -euo pipefail

# Installs the system packages the workspace needs but that the Claude Code on
# the web container ships without:
#   - libasound2-dev (ALSA) -> alsa-sys, pulled in by kira (audio)
#   - libudev-dev          -> libudev-sys, pulled in by gilrs (gamepad)
#   - mesa-vulkan-drivers  -> lavapipe, the software Vulkan driver that stands
#     in for the GPU: frame captures and GPU tests draw on it
# Without the libraries `cargo build`/`test`/`clippy` fail in their build
# scripts; without the driver captures fail and GPU tests skip.

# Async: the session starts immediately and the install runs in the
# background. The packages only need to be present before the first build/test,
# not before work begins.
echo '{"async": true, "asyncTimeout": 300000}'

# Only the remote (web) container needs this; local machines already have it.
if [ "${CLAUDE_CODE_REMOTE:-}" != "true" ]; then
  exit 0
fi

# Idempotent fast path: everything present means a cached container reuse.
if pkg-config --exists alsa libudev 2>/dev/null &&
  dpkg -s mesa-vulkan-drivers >/dev/null 2>&1; then
  exit 0
fi

SUDO=""
if [ "$(id -u)" -ne 0 ]; then
  SUDO="sudo"
fi

export DEBIAN_FRONTEND=noninteractive
# Refresh only the main Ubuntu sources. The container ships extra third-party
# PPAs (deadsnakes, ondrej/php) that the network policy blocks (403); a plain
# `apt-get update` exits non-zero on those and, under `set -e`, would abort
# before the install below ever runs. Dir::Etc::sourceparts="-" ignores
# everything in sources.list.d so the failing PPAs can't sink the update.
$SUDO apt-get update -qq -o Dir::Etc::sourceparts="-" -o APT::Get::List-Cleanup="0"
$SUDO apt-get install -y -qq libasound2-dev libudev-dev mesa-vulkan-drivers >&2
