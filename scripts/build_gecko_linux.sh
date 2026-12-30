#!/usr/bin/env bash
set -euo pipefail

# Fetches (if needed), patches, and builds Mozilla Gecko (esr153) for Aether Browser on Linux.
# Usage:
#   ./scripts/build_gecko_linux.sh [--skip-bootstrap]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
GECKO_SRC="$REPO_ROOT/engine/gecko-src"
GECKO_OBJ="$REPO_ROOT/engine/obj-gecko"
PATCH_FILE="$REPO_ROOT/engine/gecko/patches/0001-aether-headless-host-and-shm-compositor.patch"
GECKO_BRANCH="${GECKO_BRANCH:-esr153}"
GECKO_REPO="${GECKO_REPO:-https://github.com/mozilla-firefox/firefox.git}"
SKIP_BOOTSTRAP=0

for arg in "$@"; do
  case "$arg" in
    --skip-bootstrap)
      SKIP_BOOTSTRAP=1
      ;;
    -h|--help)
      echo "Usage: $0 [--skip-bootstrap]"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

for tool in git python3 curl; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "Missing required tool: $tool" >&2
    exit 1
  fi
done

if [ ! -f "$PATCH_FILE" ]; then
  echo "Missing Gecko patch: $PATCH_FILE" >&2
  exit 1
fi

if [ ! -d "$GECKO_SRC/.git" ]; then
  echo "Cloning Mozilla Gecko ($GECKO_BRANCH) into $GECKO_SRC..."
  mkdir -p "$(dirname "$GECKO_SRC")"
  git clone --depth=1 --branch "$GECKO_BRANCH" "$GECKO_REPO" "$GECKO_SRC"
fi

if [ ! -f "$GECKO_SRC/widget/headless/AetherFrameBridge.cpp" ]; then
  echo "Applying Aether headless & shared-memory Gecko patch..."
  git -C "$GECKO_SRC" apply --whitespace=nowarn "$PATCH_FILE"
else
  echo "Gecko patch already present in $GECKO_SRC (verifying clean match or keeping local edits)."
fi

MOZCONFIG_PATH="$GECKO_SRC/mozconfig"
cat >"$MOZCONFIG_PATH" <<EOF
mk_add_options MOZ_OBJDIR=$GECKO_OBJ
ac_add_options --enable-project=browser
ac_add_options --enable-optimize
ac_add_options --disable-debug-symbols
ac_add_options --disable-tests
ac_add_options --disable-crashreporter
ac_add_options --disable-updater
EOF

export MOZCONFIG="$MOZCONFIG_PATH"

cd "$GECKO_SRC"
if [ "$SKIP_BOOTSTRAP" -eq 0 ]; then
  echo "Bootstrapping Mozilla Firefox build dependencies (--no-interactive)..."
  ./mach --no-interactive bootstrap --application-choice=browser || true
fi

echo "Building patched Mozilla Gecko runtime into $GECKO_OBJ..."
./mach build

DIST_BIN="$GECKO_OBJ/dist/bin"
if [ -x "$DIST_BIN/firefox" ] && [ ! -e "$DIST_BIN/aether-browser" ]; then
  cp -p "$DIST_BIN/firefox" "$DIST_BIN/aether-browser"
fi

echo "Patched Linux Gecko runtime ready at: $DIST_BIN"
