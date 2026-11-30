#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

VERSION="2.2.0"
ARCH="$(uname -m)"
BIN_PATH=""
OUT_DIR="${REPO_ROOT}/target/packaging/appimage"
SKIP_BUILD=0
STAGE_ONLY=0

usage() {
  cat <<'EOF'
Usage: build-appimage.sh [OPTIONS]

Build an AppImage (or staged CleverGit.AppDir) for CleverGit on Linux.

Options:
  --version <ver>     Package version (default: 2.2.0)
  --arch <arch>       Target architecture (default: uname -m)
  --bin <path>        Use prebuilt clevergit binary instead of building
  --out-dir <dir>     Output directory (default: target/packaging/appimage)
  --skip-build        Use existing target/release/clevergit without running cargo build
  --stage-only        Output staged CleverGit.AppDir without running appimagetool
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

APPIMAGETOOL_BIN="${APPIMAGETOOL:-appimagetool}"
if [[ "$STAGE_ONLY" -eq 0 ]] && ! command -v "$APPIMAGETOOL_BIN" >/dev/null 2>&1; then
  echo "Error: appimagetool not found (set APPIMAGETOOL or pass --stage-only)" >&2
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

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "${SCRIPT_DIR}/clevergit.desktop"
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

APPDIR="${WORK_DIR}/CleverGit.AppDir"

install -Dm755 "$BIN_PATH" "${APPDIR}/usr/bin/clevergit"
install -Dm755 "${SCRIPT_DIR}/AppRun" "${APPDIR}/AppRun"
install -Dm644 "${SCRIPT_DIR}/clevergit.desktop" "${APPDIR}/clevergit.desktop"
install -Dm644 "${SCRIPT_DIR}/clevergit.desktop" "${APPDIR}/usr/share/applications/clevergit.desktop"
install -Dm644 "${REPO_ROOT}/assets/clevergit-logo.png" "${APPDIR}/clevergit.png"
ln -sf "clevergit.png" "${APPDIR}/.DirIcon"
install -Dm644 "${REPO_ROOT}/assets/clevergit-logo.png" "${APPDIR}/usr/share/icons/hicolor/512x512/apps/clevergit.png"
install -Dm644 "${REPO_ROOT}/assets/clevergit-icon-studio.svg" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/clevergit.svg"
install -Dm644 "${REPO_ROOT}/assets/clevergit-logo.png" "${APPDIR}/usr/share/pixmaps/clevergit.png"
install -Dm644 "${REPO_ROOT}/LICENSE" "${APPDIR}/usr/share/doc/clevergit/LICENSE"

mkdir -p "$OUT_DIR"

if [[ "$STAGE_ONLY" -eq 1 ]]; then
  rm -rf "${OUT_DIR:?}/CleverGit.AppDir"
  cp -a "$APPDIR" "${OUT_DIR}/CleverGit.AppDir"
  echo "Staged AppDir at: ${OUT_DIR}/CleverGit.AppDir"
else
  OUT_IMAGE="${OUT_DIR}/CleverGit-${VERSION}-${ARCH}.AppImage"
  ARCH="$ARCH" "$APPIMAGETOOL_BIN" "$APPDIR" "$OUT_IMAGE"
  echo "Built AppImage: ${OUT_IMAGE}"
fi
