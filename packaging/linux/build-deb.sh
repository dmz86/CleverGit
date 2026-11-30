#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

VERSION="2.2.0"
ARCH="$(dpkg --print-architecture 2>/dev/null || echo "amd64")"
BIN_PATH=""
OUT_DIR="${REPO_ROOT}/target/packaging/deb"
SKIP_BUILD=0
STAGE_ONLY=0

usage() {
  cat <<'EOF'
Usage: build-deb.sh [OPTIONS]

Build a Debian (.deb) package (or staged directory) for CleverGit.

Options:
  --version <ver>     Package version (default: 2.2.0)
  --arch <deb-arch>   Debian architecture (default: dpkg --print-architecture or amd64)
  --bin <path>        Use prebuilt clevergit binary instead of building
  --out-dir <dir>     Output directory (default: target/packaging/deb)
  --skip-build        Use existing target/release/clevergit without running cargo build
  --stage-only        Copy staged package directory to out-dir instead of invoking dpkg-deb
  -h, --help          Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version)
      [[ $# -ge 2 ]] || { echo "Error: --version requires an argument" >&2; exit 1; }
      VERSION="$2"
      shift 2
      ;;
    --arch)
      [[ $# -ge 2 ]] || { echo "Error: --arch requires an argument" >&2; exit 1; }
      ARCH="$2"
      shift 2
      ;;
    --bin)
      [[ $# -ge 2 ]] || { echo "Error: --bin requires an argument" >&2; exit 1; }
      [[ -n "$2" ]] || { echo "Error: --bin requires a non-empty path" >&2; exit 1; }
      BIN_PATH="$2"
      shift 2
      ;;
    --out-dir)
      [[ $# -ge 2 ]] || { echo "Error: --out-dir requires an argument" >&2; exit 1; }
      OUT_DIR="$2"
      shift 2
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --stage-only)
      STAGE_ONLY=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

if [[ ! "$VERSION" =~ ^[A-Za-z0-9][A-Za-z0-9.+:~-]*$ ]]; then
  echo "Error: Invalid version string: '$VERSION'" >&2
  exit 1
fi
if [[ ! "$ARCH" =~ ^[A-Za-z0-9][A-Za-z0-9_-]*$ ]]; then
  echo "Error: Invalid architecture string: '$ARCH'" >&2
  exit 1
fi

if [[ "$STAGE_ONLY" -eq 0 ]] && ! command -v dpkg-deb >/dev/null 2>&1; then
  echo "Error: dpkg-deb is required to build .deb packages (or pass --stage-only)" >&2
  exit 1
fi

if [[ -z "$BIN_PATH" ]]; then
  BIN_PATH="${REPO_ROOT}/target/release/clevergit"
  if [[ "$SKIP_BUILD" -eq 0 ]]; then
    command -v cargo >/dev/null 2>&1 || { echo "Error: cargo not found in PATH" >&2; exit 1; }
    (cd "$REPO_ROOT" && cargo build --release --bin clevergit)
  fi
elif [[ "$BIN_PATH" != /* ]]; then
  BIN_PATH="$(pwd)/${BIN_PATH}"
fi

if [[ ! -f "$BIN_PATH" ]]; then
  echo "Error: Binary not found at '$BIN_PATH'" >&2
  exit 1
fi

if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="$(pwd)/${OUT_DIR}"
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

PKG_NAME="clevergit_${VERSION}_${ARCH}"
PKG_ROOT="${WORK_DIR}/${PKG_NAME}"

install -Dm755 "$BIN_PATH" "${PKG_ROOT}/usr/bin/clevergit"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "${SCRIPT_DIR}/clevergit.desktop"
fi
install -Dm644 "${SCRIPT_DIR}/clevergit.desktop" "${PKG_ROOT}/usr/share/applications/clevergit.desktop"

install -Dm644 "${REPO_ROOT}/assets/clevergit-logo.png" "${PKG_ROOT}/usr/share/icons/hicolor/512x512/apps/clevergit.png"
install -Dm644 "${REPO_ROOT}/assets/clevergit-icon-studio.svg" "${PKG_ROOT}/usr/share/icons/hicolor/scalable/apps/clevergit.svg"
install -Dm644 "${REPO_ROOT}/assets/clevergit-logo.png" "${PKG_ROOT}/usr/share/pixmaps/clevergit.png"
install -Dm644 "${REPO_ROOT}/LICENSE" "${PKG_ROOT}/usr/share/doc/clevergit/copyright"

mkdir -p "${PKG_ROOT}/DEBIAN"
chmod 0755 "${PKG_ROOT}/DEBIAN"

cat > "${PKG_ROOT}/DEBIAN/postinst" <<'POSTINST'
#!/bin/sh
set -e
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
POSTINST
chmod 0755 "${PKG_ROOT}/DEBIAN/postinst"

cat > "${PKG_ROOT}/DEBIAN/postrm" <<'POSTRM'
#!/bin/sh
set -e
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
POSTRM
chmod 0755 "${PKG_ROOT}/DEBIAN/postrm"

sed \
  -e "s|@VERSION@|${VERSION}|g" \
  -e "s|@ARCH@|${ARCH}|g" \
  "${SCRIPT_DIR}/deb-control.in" > "${PKG_ROOT}/DEBIAN/control"
chmod 0644 "${PKG_ROOT}/DEBIAN/control"

mkdir -p "$OUT_DIR"

if [[ "$STAGE_ONLY" -eq 1 ]]; then
  rm -rf "${OUT_DIR:?}/${PKG_NAME}"
  cp -a "$PKG_ROOT" "${OUT_DIR}/${PKG_NAME}"
  echo "Staged .deb root at: ${OUT_DIR}/${PKG_NAME}"
else
  OUT_DEB="${OUT_DIR}/${PKG_NAME}.deb"
  dpkg-deb --build --root-owner-group "$PKG_ROOT" "$OUT_DEB"
  echo "Built Debian package: ${OUT_DEB}"
fi
