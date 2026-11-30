#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

VERSION="2.2.0"
ARCH="$(uname -m)"
BIN_PATH=""
OUT_DIR="${REPO_ROOT}/target/packaging/macos"
SKIP_BUILD=0
STAGE_ONLY=0

usage() {
  cat <<'EOF'
Usage: build-dmg.sh [OPTIONS]

Stage a macOS CleverGit.app bundle and optionally wrap it in a .dmg image
(unsigned local bundle; Apple Developer notarization/codesign is not included).

Options:
  --version <ver>     Bundle/DMG version (default: 2.2.0)
  --arch <arch>       Target architecture label (default: uname -m)
  --bin <path>        Use prebuilt clevergit binary instead of building
  --out-dir <dir>     Output directory (default: target/packaging/macos)
  --skip-build        Use existing target/release/clevergit without running cargo build
  --stage-only        Copy staged CleverGit.app to out-dir instead of creating a .dmg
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

if [[ "$STAGE_ONLY" -eq 0 ]]; then
  if ! command -v create-dmg >/dev/null 2>&1 && ! command -v hdiutil >/dev/null 2>&1; then
    echo "Error: hdiutil or create-dmg is required on macOS to build .dmg (or pass --stage-only)" >&2
    exit 1
  fi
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

DMG_STAGE="${WORK_DIR}/dmg"
APP_DIR="${DMG_STAGE}/CleverGit.app"
CONTENTS_DIR="${APP_DIR}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"

mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"
install -m755 "$BIN_PATH" "${MACOS_DIR}/clevergit"
install -m644 "${SCRIPT_DIR}/Info.plist" "${CONTENTS_DIR}/Info.plist"
install -m644 "${REPO_ROOT}/LICENSE" "${RESOURCES_DIR}/LICENSE"
printf 'APPL????' > "${CONTENTS_DIR}/PkgInfo"

if command -v plutil >/dev/null 2>&1; then
  plutil -replace CFBundleShortVersionString -string "$VERSION" "${CONTENTS_DIR}/Info.plist"
  plutil -replace CFBundleVersion -string "$VERSION" "${CONTENTS_DIR}/Info.plist"
elif command -v python3 >/dev/null 2>&1; then
  python3 - "${CONTENTS_DIR}/Info.plist" "$VERSION" <<'PY'
import plistlib, sys
plist_path, version = sys.argv[1], sys.argv[2]
with open(plist_path, "rb") as f:
    data = plistlib.load(f)
data["CFBundleShortVersionString"] = version
data["CFBundleVersion"] = version
with open(plist_path, "wb") as f:
    plistlib.dump(data, f)
PY
else
  sed -i.bak \
    -e "s|<string>2\.2\.0</string>|<string>${VERSION}</string>|g" \
    "${CONTENTS_DIR}/Info.plist"
  rm -f "${CONTENTS_DIR}/Info.plist.bak"
fi

SRC_PNG="${REPO_ROOT}/assets/clevergit-logo.png"
if command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
  ICONSET_DIR="${WORK_DIR}/clevergit.iconset"
  mkdir -p "$ICONSET_DIR"
  sips -z 16 16     "$SRC_PNG" --out "${ICONSET_DIR}/icon_16x16.png" >/dev/null
  sips -z 32 32     "$SRC_PNG" --out "${ICONSET_DIR}/icon_16x16@2x.png" >/dev/null
  sips -z 32 32     "$SRC_PNG" --out "${ICONSET_DIR}/icon_32x32.png" >/dev/null
  sips -z 64 64     "$SRC_PNG" --out "${ICONSET_DIR}/icon_32x32@2x.png" >/dev/null
  sips -z 128 128   "$SRC_PNG" --out "${ICONSET_DIR}/icon_128x128.png" >/dev/null
  sips -z 256 256   "$SRC_PNG" --out "${ICONSET_DIR}/icon_128x128@2x.png" >/dev/null
  sips -z 256 256   "$SRC_PNG" --out "${ICONSET_DIR}/icon_256x256.png" >/dev/null
  sips -z 512 512   "$SRC_PNG" --out "${ICONSET_DIR}/icon_256x256@2x.png" >/dev/null
  sips -z 512 512   "$SRC_PNG" --out "${ICONSET_DIR}/icon_512x512.png" >/dev/null
  cp "$SRC_PNG" "${ICONSET_DIR}/icon_512x512@2x.png"
  iconutil -c icns "$ICONSET_DIR" -o "${RESOURCES_DIR}/clevergit.icns"
else
  echo "Warning: sips/iconutil not available; copying PNG icon fallback into Resources/" >&2
  install -m644 "$SRC_PNG" "${RESOURCES_DIR}/clevergit-logo.png"
fi

mkdir -p "$OUT_DIR"

if [[ "$STAGE_ONLY" -eq 1 ]]; then
  rm -rf "${OUT_DIR:?}/CleverGit.app"
  cp -R "$APP_DIR" "${OUT_DIR}/CleverGit.app"
  echo "Staged macOS app bundle at: ${OUT_DIR}/CleverGit.app"
else
  ln -s /Applications "${DMG_STAGE}/Applications"
  OUT_DMG="${OUT_DIR}/CleverGit-${VERSION}-${ARCH}.dmg"
  rm -f "$OUT_DMG"
  if command -v create-dmg >/dev/null 2>&1; then
    create-dmg \
      --volname "CleverGit ${VERSION}" \
      --window-pos 200 120 \
      --window-size 600 400 \
      --icon-size 100 \
      --icon "CleverGit.app" 150 185 \
      --app-drop-link 450 185 \
      "$OUT_DMG" \
      "$DMG_STAGE"
  else
    hdiutil create \
      -volname "CleverGit ${VERSION}" \
      -srcfolder "$DMG_STAGE" \
      -ov \
      -format UDZO \
      "$OUT_DMG"
  fi
  echo "Built macOS DMG: ${OUT_DMG}"
fi
