#!/bin/sh
# Start craftbert (Tauri app). Bedrock Linux: webkit2gtk-4.1 only exists in the Arch
# stratum, so build + run there. Builds a release binary on first use.
#
#   scripts/craftbert.sh                 normal start (data: ~/.local/share/craftbert)
#   CRAFTBERT_DATA=/tmp/cb scripts/craftbert.sh   separate data root (tests)
#   CRAFTBERT_PROFILE=debug scripts/craftbert.sh  use the debug build
set -eu
REPO=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
PROFILE=${CRAFTBERT_PROFILE:-release}
TARGET_DIR=${CRAFTBERT_TARGET_DIR:-$REPO/target/arch}
BIN=$TARGET_DIR/$PROFILE/craftbert
CARGO=${CARGO:-$HOME/.cargo/bin/cargo}

STRAT=""
if command -v strat >/dev/null 2>&1; then STRAT="strat arch"; fi

if [ ! -x "$BIN" ] || [ "${CRAFTBERT_REBUILD:-0}" = 1 ]; then
    if [ "$PROFILE" = release ]; then FLAG=--release; else FLAG=; fi
    (cd "$REPO" && CARGO_TARGET_DIR="$TARGET_DIR" $STRAT "$CARGO" build $FLAG -p craftbert)
fi

# WebKitGTK on Wayland with the NVIDIA card: the DMA-BUF renderer is the usual
# source of blank/flickering windows; the GL compositor still works without it.
# The game needs the GPU driver (NVIDIA libGL/EGL) of the Void stratum; the Arch
# stratum only has Mesa, so LWJGL dies with GLXBadCurrentWindow there.
# (A non-empty `game_wrapper` in settings.toml wins over this.)
if [ -n "$STRAT" ]; then
    export CRAFTBERT_GAME_WRAPPER=${CRAFTBERT_GAME_WRAPPER-strat void}
fi
export WEBKIT_DISABLE_DMABUF_RENDERER=${WEBKIT_DISABLE_DMABUF_RENDERER:-1}
# A DRI_PRIME inherited from the session breaks EGL in the Arch stratum.
unset DRI_PRIME

exec $STRAT "$BIN" "$@"
