#!/usr/bin/env bash
set -euo pipefail

# Builds Aether Browser on Linux and stages a clean portable tarball + Debian (.deb) package under dist/.
# Usage:
#   ./scripts/build_linux.sh [--with-gecko] [--skip-bootstrap] [--skip-package] [--deb] [--no-deb]

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_ROOT"

WITH_GECKO=0
SKIP_BOOTSTRAP=0
SKIP_PACKAGE=0
WANT_DEB="auto"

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
    --deb)
      WANT_DEB="yes"
      ;;
    --no-deb)
      WANT_DEB="no"
      ;;
    -h|--help)
      echo "Usage: $0 [--with-gecko] [--skip-bootstrap] [--skip-package] [--deb] [--no-deb]"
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

map_deb_arch() {
  case "$1" in
    x86_64|amd64) echo "amd64" ;;
    aarch64|arm64) echo "arm64" ;;
    armv7l|armhf) echo "armhf" ;;
    *)
      if command -v dpkg >/dev/null 2>&1; then
        dpkg --print-architecture
      else
        echo "$1"
      fi
      ;;
  esac
}

build_deb_package() {
  local deb_arch deb_ver deb_root out_deb installed_kb dpkg_flags
  deb_arch="$(map_deb_arch "$ARCH")"
  deb_ver="${VERSION//_/-}"
  deb_root="$REPO_ROOT/dist/deb/aether-browser_${deb_ver}_${deb_arch}"
  out_deb="$REPO_ROOT/dist/aether-browser_${deb_ver}_${deb_arch}.deb"

  rm -rf "$deb_root"
  mkdir -p \
    "$deb_root/DEBIAN" \
    "$deb_root/opt/aether-browser" \
    "$deb_root/usr/bin" \
    "$deb_root/usr/share/applications"

  cp -a "$STAGE_DIR/." "$deb_root/opt/aether-browser/"
  rm -f "$deb_root/opt/aether-browser/aether-browser.desktop"
  ln -s /opt/aether-browser/aether-browser "$deb_root/usr/bin/aether-browser"

  cat >"$deb_root/usr/share/applications/aether-browser.desktop" <<EOF
[Desktop Entry]
Version=1.0
Name=Aether Browser
GenericName=Web Browser
Comment=Privacy-focused Rust + Mozilla Gecko browser with Liquid Glass UI
Exec=/usr/bin/aether-browser %U
Icon=aether-browser
Terminal=false
Type=Application
Categories=Network;WebBrowser;
MimeType=text/html;text/xml;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;
StartupWMClass=aether-browser
StartupNotify=true
EOF
  chmod 0644 "$deb_root/usr/share/applications/aether-browser.desktop"

  for sz in 16 24 32 48 64 128 256 512; do
    local icon_src="$REPO_ROOT/liquid-glass/png/aether-${sz}.png"
    if [ -f "$icon_src" ]; then
      local icon_dir="$deb_root/usr/share/icons/hicolor/${sz}x${sz}/apps"
      mkdir -p "$icon_dir"
      cp -p "$icon_src" "$icon_dir/aether-browser.png"
      chmod 0644 "$icon_dir/aether-browser.png"
    fi
  done

  installed_kb="$(du -ks "$deb_root/opt" "$deb_root/usr" | awk '{sum+=$1} END {print sum+0}')"
  cat >"$deb_root/DEBIAN/control" <<EOF
Package: aether-browser
Version: ${deb_ver}
Section: web
Priority: optional
Architecture: ${deb_arch}
Maintainer: remusiasty <https://github.com/remusiasty/aether-browser>
Homepage: https://github.com/remusiasty/aether-browser
Installed-Size: ${installed_kb}
Provides: www-browser, x-www-browser
Depends: libc6 (>= 2.34), libstdc++6, libgtk-3-0t64 | libgtk-3-0, libglib2.0-0t64 | libglib2.0-0, libdbus-glib-1-2, libdbus-1-3, libx11-6, libx11-xcb1, libxcomposite1, libxdamage1, libxext6, libxfixes3, libxrandr2, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libfontconfig1, libfreetype6, libpango-1.0-0, libpangocairo-1.0-0, libcairo2, libgdk-pixbuf-2.0-0, libasound2t64 | libasound2, libvulkan1, libgl1, libegl1, xdg-utils
Description: Privacy-focused desktop web browser written in Rust with Mozilla Gecko
 Aether Browser pairs a GPU-rendered Rust UI shell (rust-glass) with a
 hardened Mozilla Gecko (ESR 153) engine supporting WebExtensions,
 container isolation, vertical workspaces, and built-in adblocking.
EOF
  chmod 0644 "$deb_root/DEBIAN/control"

  cat >"$deb_root/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = "configure" ]; then
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || true
  fi
  if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
  fi
  if command -v update-alternatives >/dev/null 2>&1; then
    update-alternatives --install /usr/bin/x-www-browser x-www-browser /usr/bin/aether-browser 40 || true
    update-alternatives --install /usr/bin/gnome-www-browser gnome-www-browser /usr/bin/aether-browser 40 || true
  fi
fi
exit 0
EOF
  chmod 0755 "$deb_root/DEBIAN/postinst"

  cat >"$deb_root/DEBIAN/prerm" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = "remove" ] || [ "$1" = "deconfigure" ]; then
  if command -v update-alternatives >/dev/null 2>&1; then
    update-alternatives --remove x-www-browser /usr/bin/aether-browser || true
    update-alternatives --remove gnome-www-browser /usr/bin/aether-browser || true
  fi
fi
exit 0
EOF
  chmod 0755 "$deb_root/DEBIAN/prerm"

  if dpkg-deb --help 2>&1 | grep -q -- '--root-owner-group'; then
    dpkg_flags="--root-owner-group"
  else
    dpkg_flags=""
  fi
  dpkg-deb $dpkg_flags --build "$deb_root" "$out_deb"
  echo "Debian package:       $out_deb"
}

if [ "$WANT_DEB" = "yes" ]; then
  if ! command -v dpkg-deb >/dev/null 2>&1; then
    echo "Error: --deb requested but dpkg-deb is not installed (install dpkg)." >&2
    exit 1
  fi
  build_deb_package
elif [ "$WANT_DEB" = "auto" ] && command -v dpkg-deb >/dev/null 2>&1; then
  build_deb_package
fi
