#!/usr/bin/env bash
set -euo pipefail

# Build & verify CleverGit across the last 4 Ubuntu LTS releases:
#   - Ubuntu 20.04 LTS (Focal Fossa, glibc 2.31)
#   - Ubuntu 22.04 LTS (Jammy Jellyfish, glibc 2.35)
#   - Ubuntu 24.04 LTS (Noble Numbat, glibc 2.39)
#   - Ubuntu 26.04 LTS (Resolute Raccoon, glibc 2.43)
#
# Outputs in release/:
#   - clevergit_<ver>_ubuntu20.04_amd64.deb
#   - clevergit_<ver>_ubuntu22.04_amd64.deb
#   - clevergit_<ver>_ubuntu24.04_amd64.deb
#   - clevergit_<ver>_ubuntu26.04_amd64.deb
#   - CleverGit-<ver>-x86_64.AppImage      (built against glibc 2.31 -> runs on all 4 LTS)
#   - clevergit-<ver>-linux-x86_64         (standalone binary built against glibc 2.31)
#   - clevergit-v<ver>-linux-x86_64.tar.gz (portable tarball built against glibc 2.31)
#   - SHA256SUMS.txt

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

VERSION="${1:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${REPO_ROOT}/Cargo.toml" | head -n 1)}"
if [[ -z "${VERSION}" ]]; then
  echo "Error: Could not determine workspace version from Cargo.toml" >&2
  exit 1
fi

RELEASE_DIR="${REPO_ROOT}/release"
STAGE_BASE="${REPO_ROOT}/target/ubuntu-lts-stage"
HOST_UID="$(id -u)"
HOST_GID="$(id -g)"

RUSTUP_DIR="${RUSTUP_HOME:-${HOME}/.rustup}"
CARGO_DIR="${CARGO_HOME:-${HOME}/.cargo}"
TOOLCHAIN_DIR="$(ls -d "${RUSTUP_DIR}/toolchains/stable-"*x86_64* 2>/dev/null | head -n 1)"
if [[ -z "${TOOLCHAIN_DIR}" ]]; then
  echo "Error: Could not find stable x86_64 rustup toolchain under ${RUSTUP_DIR}/toolchains" >&2
  exit 1
fi
CONTAINER_TOOLCHAIN="/rustup/toolchains/$(basename "${TOOLCHAIN_DIR}")"

APPIMAGE_RUNTIME="${APPIMAGE_RUNTIME:-}"
if [[ -z "${APPIMAGE_RUNTIME}" ]]; then
  for cand in \
    "${REPO_ROOT}/packaging/linux/runtime-x86_64" \
    "${HOME}/.gemini/antigravity/brain/63d26ac3-4051-4431-acfc-2021cc461cbb/scratch/runtime-x86_64"; do
    if [[ -f "${cand}" ]]; then
      APPIMAGE_RUNTIME="${cand}"
      break
    fi
  done
fi

LTS_VERSIONS=("20.04" "22.04" "24.04" "26.04")

mkdir -p "${RELEASE_DIR}" "${STAGE_BASE}"
rm -f "${RELEASE_DIR}"/clevergit_*"_amd64.deb" \
      "${RELEASE_DIR}"/CleverGit-*-x86_64.AppImage \
      "${RELEASE_DIR}"/clevergit-*-linux-x86_64 \
      "${RELEASE_DIR}"/clevergit-v*-linux-x86_64.tar.gz \
      "${RELEASE_DIR}"/SHA256SUMS.txt

echo "=== Building CleverGit v${VERSION} for Ubuntu LTS Matrix (${LTS_VERSIONS[*]}) ==="

for lts in "${LTS_VERSIONS[@]}"; do
  echo ""
  echo ">>> [Ubuntu ${lts} LTS] Compiling native release binary inside ubuntu:${lts}..."
  TARGET_SUBDIR="target/lts-ubuntu-${lts}"
  OUT_BIN_DIR="${STAGE_BASE}/ubuntu-${lts}"
  mkdir -p "${REPO_ROOT}/${TARGET_SUBDIR}" "${OUT_BIN_DIR}"

  docker run --rm \
    -v "${REPO_ROOT}:/work" \
    -v "${RUSTUP_DIR}:/rustup:ro" \
    -v "${CARGO_DIR}/registry:/cargo-ro/registry:ro" \
    -v "${CARGO_DIR}/git:/cargo-ro/git:ro" \
    -e DEBIAN_FRONTEND=noninteractive \
    -e RUSTUP_HOME=/rustup \
    -e CARGO_HOME=/tmp/cargo-home \
    -e CARGO_TARGET_DIR="/work/${TARGET_SUBDIR}" \
    -e PATH="${CONTAINER_TOOLCHAIN}/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin" \
    "ubuntu:${lts}" \
    bash -euo pipefail -c "
      mkdir -p /tmp/cargo-home
      ln -s /cargo-ro/registry /tmp/cargo-home/registry
      ln -s /cargo-ro/git /tmp/cargo-home/git
      apt-get update -qq
      apt-get install -y -qq --no-install-recommends build-essential pkg-config ca-certificates >/dev/null
      cd /work
      cargo build --release --offline --bin clevergit
      strip --strip-unneeded '/work/${TARGET_SUBDIR}/release/clevergit'
      install -Dm755 '/work/${TARGET_SUBDIR}/release/clevergit' '/work/target/ubuntu-lts-stage/ubuntu-${lts}/clevergit'
      chown -R ${HOST_UID}:${HOST_GID} '/work/${TARGET_SUBDIR}' '/work/target/ubuntu-lts-stage/ubuntu-${lts}'
    "

  DEB_VER="${VERSION}~ubuntu${lts}"
  DEB_TMP_DIR="${STAGE_BASE}/deb-${lts}"
  rm -rf "${DEB_TMP_DIR}"
  mkdir -p "${DEB_TMP_DIR}"

  "${REPO_ROOT}/packaging/linux/build-deb.sh" \
    --version "${DEB_VER}" \
    --arch amd64 \
    --bin "${OUT_BIN_DIR}/clevergit" \
    --out-dir "${DEB_TMP_DIR}"

  FINAL_DEB="${RELEASE_DIR}/clevergit_${VERSION}_ubuntu${lts}_amd64.deb"
  mv "${DEB_TMP_DIR}/clevergit_${DEB_VER}_amd64.deb" "${FINAL_DEB}"
  echo ">>> [Ubuntu ${lts} LTS] Packaged ${FINAL_DEB}"
done

BASELINE_BIN="${STAGE_BASE}/ubuntu-20.04/clevergit"

echo ""
echo ">>> Packaging universal standalone binary & portable tarball (glibc 2.31 baseline)..."
STANDALONE_BIN="${RELEASE_DIR}/clevergit-${VERSION}-linux-x86_64"
install -Dm755 "${BASELINE_BIN}" "${STANDALONE_BIN}"

TAR_STAGE="${STAGE_BASE}/tarball/clevergit-v${VERSION}-linux-x86_64"
rm -rf "${STAGE_BASE}/tarball"
mkdir -p "${TAR_STAGE}/icons"
install -Dm755 "${BASELINE_BIN}" "${TAR_STAGE}/clevergit"
install -Dm644 "${REPO_ROOT}/packaging/linux/clevergit.desktop" "${TAR_STAGE}/clevergit.desktop"
install -Dm644 "${REPO_ROOT}/assets/clevergit-logo.png" "${TAR_STAGE}/icons/clevergit.png"
install -Dm644 "${REPO_ROOT}/assets/clevergit-icon-studio.svg" "${TAR_STAGE}/icons/clevergit.svg"
install -Dm644 "${REPO_ROOT}/README.md" "${TAR_STAGE}/README.md"
install -Dm644 "${REPO_ROOT}/CHANGELOG.md" "${TAR_STAGE}/CHANGELOG.md"
install -Dm644 "${REPO_ROOT}/LICENSE" "${TAR_STAGE}/LICENSE"

TAR_OUT="${RELEASE_DIR}/clevergit-v${VERSION}-linux-x86_64.tar.gz"
tar -C "${STAGE_BASE}/tarball" -czf "${TAR_OUT}" "clevergit-v${VERSION}-linux-x86_64"
echo ">>> Packaged ${TAR_OUT}"

echo ""
echo ">>> Packaging universal AppImage (glibc 2.31 baseline)..."
APPDIR_STAGE="${STAGE_BASE}/appimage"
rm -rf "${APPDIR_STAGE}"
mkdir -p "${APPDIR_STAGE}"

if command -v appimagetool >/dev/null 2>&1; then
  "${REPO_ROOT}/packaging/linux/build-appimage.sh" \
    --version "${VERSION}" \
    --arch x86_64 \
    --bin "${BASELINE_BIN}" \
    --out-dir "${RELEASE_DIR}"
else
  if [[ -z "${APPIMAGE_RUNTIME}" || ! -f "${APPIMAGE_RUNTIME}" ]]; then
    echo "Downloading official AppImage Type-2 static runtime..."
    APPIMAGE_RUNTIME="${STAGE_BASE}/runtime-x86_64"
    curl -fsSL -o "${APPIMAGE_RUNTIME}" \
      "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64"
  fi
  "${REPO_ROOT}/packaging/linux/build-appimage.sh" \
    --version "${VERSION}" \
    --arch x86_64 \
    --bin "${BASELINE_BIN}" \
    --out-dir "${APPDIR_STAGE}" \
    --stage-only

  SQUASHFS_TMP="${APPDIR_STAGE}/clevergit.squashfs"
  mksquashfs "${APPDIR_STAGE}/CleverGit.AppDir" "${SQUASHFS_TMP}" \
    -root-owned -noappend -comp gzip >/dev/null
  OUT_APPIMAGE="${RELEASE_DIR}/CleverGit-${VERSION}-x86_64.AppImage"
  cat "${APPIMAGE_RUNTIME}" "${SQUASHFS_TMP}" > "${OUT_APPIMAGE}"
  chmod 0755 "${OUT_APPIMAGE}"
  echo ">>> Packaged ${OUT_APPIMAGE}"
fi

echo ""
echo "=== Verifying .deb installation & binary ABI on clean Ubuntu 20.04, 22.04, 24.04, 26.04 LTS containers ==="
for lts in "${LTS_VERSIONS[@]}"; do
  DEB_FILE="clevergit_${VERSION}_ubuntu${lts}_amd64.deb"
  docker run --rm \
    -v "${RELEASE_DIR}:/rel:ro" \
    "ubuntu:${lts}" \
    bash -euo pipefail -c "
      echo -n '[Verify Ubuntu ${lts}] glibc: ' && ldd --version | sed -n '1p'
      dpkg --unpack '/rel/${DEB_FILE}' >/dev/null
      /usr/bin/clevergit --version
      '/rel/clevergit-${VERSION}-linux-x86_64' --version
    "
done

(
  cd "${RELEASE_DIR}"
  sha256sum \
    "clevergit_${VERSION}_ubuntu20.04_amd64.deb" \
    "clevergit_${VERSION}_ubuntu22.04_amd64.deb" \
    "clevergit_${VERSION}_ubuntu24.04_amd64.deb" \
    "clevergit_${VERSION}_ubuntu26.04_amd64.deb" \
    "CleverGit-${VERSION}-x86_64.AppImage" \
    "clevergit-${VERSION}-linux-x86_64" \
    "clevergit-v${VERSION}-linux-x86_64.tar.gz" > SHA256SUMS.txt
)

echo ""
echo "=== All Ubuntu LTS artifacts built and verified in ${RELEASE_DIR} ==="
cat "${RELEASE_DIR}/SHA256SUMS.txt"
