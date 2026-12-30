#!/usr/bin/env bash
set -euo pipefail

# Builds Aether Browser on Linux and stages a clean portable tarball under dist/.
# Usage:
#   ./scripts/build_linux.sh [--with-gecko] [--skip-bootstrap] [--skip-package]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_ROOT"

WITH_GECKO=0
SKIP_BOOTSTRAP=0
SKIP_PACKAGE=0

for arg in "$@"; do
  case "$arg" in
    --with-gecko)
      WITH_GECKO=1
      ;;
    --skip-bootstrap)
      SKIP_BOOTSTRAP=1
      ;;
    --skip-package)
      SKIP_PACKAGE=1
      ;;
    -h|--help)
      echo "Usage: $0 [--with-gecko] [--skip-bootstrap] [--skip-package]"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

for cmd in cargo rustc git; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "Missing required build tool: $cmd" >&2
    exit 1
  fi
done

find_gecko_bin_dir() {
  if [ -n "${AETHER_GECKO_BIN:-}" ] && [ -f "$AETHER_GECKO_BIN" ]; then
    dirname "$AETHER_GECKO_BIN"
    return 0
  fi
  for candidate in \
    "$REPO_ROOT/engine/obj-gecko/dist/bin/aether-browser" \
    "$REPO_ROOT/engine/obj-gecko/dist/bin/firefox" \
    "$REPO_ROOT/engine/runtime/aether-browser" \
    "$REPO_ROOT/engine/runtime/firefox"
  do
    if [ -x "$candidate" ]; then
      dirname "$candidate"
      return 0
    fi
  done
  return 1
}

if ! GECKO_BIN_DIR="$(find_gecko_bin_dir)"; then
  if [ "$WITH_GECKO" -eq 1 ]; then
    if [ "$SKIP_BOOTSTRAP" -eq 1 ]; then
      "$SCRIPT_DIR/build_gecko_linux.sh" --skip-bootstrap
    else
      "$SCRIPT_DIR/build_gecko_linux.sh"
    fi
    GECKO_BIN_DIR="$(find_gecko_bin_dir)"
  else
    cat >&2 <<EOF
Error: Patched Gecko Linux runtime was not found under:
  - engine/obj-gecko/dist/bin/{aether-browser,firefox}
  - engine/runtime/{aether-browser,firefox}

Run with --with-gecko to clone, patch, and compile Gecko esr153 automatically:
  ./scripts/build_linux.sh --with-gecko
EOF
    exit 1
  fi
fi

VERSION="$(sed -nE 's/^display_version\s*=\s*"([^"]+)".*/\1/p' "$REPO_ROOT/Cargo.toml" | head -n1)"
if [ -z "$VERSION" ]; then
  VERSION="$(sed -nE 's/^version\s*=\s*"([^"]+)".*/\1/p' "$REPO_ROOT/Cargo.toml" | head -n1)"
fi
ARCH="$(uname -m)"

echo "Building Aether Browser v${VERSION} (${ARCH})..."
cargo build --release --bin aether-browser

BIN_OUT="$REPO_ROOT/target/release/aether-browser"
if [ "$SKIP_PACKAGE" -eq 1 ]; then
  echo "Release binary ready: $BIN_OUT"
  exit 0
fi

STAGE_NAME="aether-browser-v${VERSION}-linux-${ARCH}"
STAGE_DIR="$REPO_ROOT/dist/linux/$STAGE_NAME"
OUT_TAR="$REPO_ROOT/dist/AetherBrowser-${VERSION}-linux-${ARCH}.tar.gz"

rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR/gecko-app" "$STAGE_DIR/gecko"

cp -p "$BIN_OUT" "$STAGE_DIR/aether-browser"
chmod +x "$STAGE_DIR/aether-browser"

if [ -f "$REPO_ROOT/liquid-glass/png/aether-256.png" ]; then
  cp -p "$REPO_ROOT/liquid-glass/png/aether-256.png" "$STAGE_DIR/aether.png"
fi

cp -a "$REPO_ROOT/engine/gecko/app/." "$STAGE_DIR/gecko-app/"
rm -rf "$STAGE_DIR/gecko-app/tests" "$STAGE_DIR/gecko-app/screenshots"

# Copy patched Gecko runtime excluding test/dev/telemetry tools
rsync_ok=0
if command -v rsync >/dev/null 2>&1; then
  rsync -a \
    --exclude='xpcshell' \
    --exclude='certutil' \
    --exclude='pk12util' \
    --exclude='pingsender' \
    --exclude='default-browser-agent' \
    --exclude='gmp-fake' \
    --exclude='gmp-fakeopenh264' \
    --exclude='tests' \
    --exclude='*.debug' \
    "$GECKO_BIN_DIR/" "$STAGE_DIR/gecko/"
  rsync_ok=1
fi
if [ "$rsync_ok" -eq 0 ]; then
  cp -a "$GECKO_BIN_DIR/." "$STAGE_DIR/gecko/"
  rm -rf "$STAGE_DIR/gecko/xpcshell" "$STAGE_DIR/gecko/certutil" \
         "$STAGE_DIR/gecko/pk12util" "$STAGE_DIR/gecko/pingsender" \
         "$STAGE_DIR/gecko/gmp-fake" "$STAGE_DIR/gecko/gmp-fakeopenh264" \
         "$STAGE_DIR/gecko/tests"
fi

cat >"$STAGE_DIR/aether-browser.desktop" <<EOF
[Desktop Entry]
Name=Aether Browser
Comment=Rust + Mozilla Gecko Browser
Exec=aether-browser
Icon=aether
Type=Application
Categories=Network;WebBrowser;
EOF

mkdir -p "$REPO_ROOT/dist"
tar -C "$REPO_ROOT/dist/linux" -czf "$OUT_TAR" "$STAGE_NAME"

echo "Portable Linux stage: $STAGE_DIR"
echo "Tarball archive:      $OUT_TAR"
