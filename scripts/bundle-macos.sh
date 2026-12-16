#!/usr/bin/env bash
set -euo pipefail

INSTALL=0
LOCKED=0
PROFILE="release"
for arg in "$@"; do
    case "${arg}" in
        --install)
            INSTALL=1
            ;;
        --dist)
            PROFILE="dist"
            ;;
        --locked)
            LOCKED=1
            ;;
        -h|--help)
            echo "Usage: $0 [--install] [--dist] [--locked]"
            echo "  --install   Install dist/ShipDeck.app into /Applications/ShipDeck.app"
            echo "  --dist      Build with the slower max-LTO dist profile instead of fast release"
            echo "  --locked    Pass --locked to cargo build (requires up-to-date Cargo.lock)"
            exit 0
            ;;
        *)
            echo "Unknown option: ${arg}" >&2
            exit 1
            ;;
    esac
done

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="ShipDeck"
DIST_DIR="${ROOT_DIR}/dist"
APP_BUNDLE="${DIST_DIR}/${APP_NAME}.app"
STAGING_BUNDLE="${DIST_DIR}/.${APP_NAME}.app.staging"
CONTENTS_DIR="${STAGING_BUNDLE}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"

cd "${ROOT_DIR}"

echo "==> Building ${PROFILE} binary..."
CARGO_FLAGS=()
if [[ "${LOCKED}" -eq 1 ]]; then
    CARGO_FLAGS+=(--locked)
fi
if [[ "${PROFILE}" == "release" ]]; then
    cargo build --release ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
    BIN_PATH="${ROOT_DIR}/target/release/shipdeck"
else
    cargo build --profile "${PROFILE}" ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"}
    BIN_PATH="${ROOT_DIR}/target/${PROFILE}/shipdeck"
fi

echo "==> Assembling ${APP_BUNDLE}..."
mkdir -p "${DIST_DIR}"
rm -rf "${STAGING_BUNDLE}"
mkdir -p "${MACOS_DIR}" "${RESOURCES_DIR}"

cp "${BIN_PATH}" "${MACOS_DIR}/shipdeck"
chmod +x "${MACOS_DIR}/shipdeck"

BUILD_INFO="$("${MACOS_DIR}/shipdeck" --build-info)"
APP_VERSION="$(printf '%s\n' "${BUILD_INFO}" | sed -n 's/^version = "\(.*\)"$/\1/p')"
APP_VERSION="${APP_VERSION:-0.1.0}"
BUILT_AT="$(date +%s)"

cat > "${CONTENTS_DIR}/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>ShipDeck</string>
    <key>CFBundleDisplayName</key>
    <string>ShipDeck</string>
    <key>CFBundleIdentifier</key>
    <string>dev.o101k.shipdeck</string>
    <key>CFBundleExecutable</key>
    <string>shipdeck</string>
    <key>CFBundleVersion</key>
    <string>${APP_VERSION}</string>
    <key>CFBundleShortVersionString</key>
    <string>${APP_VERSION}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
</dict>
</plist>
PLIST

{
    printf '%s\n' "${BUILD_INFO}"
    printf 'built_at = %s\n' "${BUILT_AT}"
} > "${RESOURCES_DIR}/update-manifest.toml"

TMP_ICON_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_ICON_DIR}" "${STAGING_BUNDLE}"' EXIT

PPM_PATH="${TMP_ICON_DIR}/AppIcon.ppm"
"${MACOS_DIR}/shipdeck" --export-icon "${PPM_PATH}"

if [[ "$(uname -s)" == "Darwin" ]]; then
    echo "==> Generating AppIcon.icns via sips & iconutil..."
    ICONSET_DIR="${TMP_ICON_DIR}/AppIcon.iconset"
    mkdir -p "${ICONSET_DIR}"

    BASE_PNG="${TMP_ICON_DIR}/AppIcon_512.png"
    sips -s format png "${PPM_PATH}" --out "${BASE_PNG}" >/dev/null

    for sz in 16 32 128 256 512; do
        sips -z "${sz}" "${sz}" "${BASE_PNG}" --out "${ICONSET_DIR}/icon_${sz}x${sz}.png" >/dev/null
        if [[ "${sz}" -le 256 ]]; then
            sz2=$((sz * 2))
            sips -z "${sz2}" "${sz2}" "${BASE_PNG}" --out "${ICONSET_DIR}/icon_${sz}x${sz}@2x.png" >/dev/null
        fi
    done

    iconutil -c icns "${ICONSET_DIR}" -o "${RESOURCES_DIR}/AppIcon.icns"

    echo "==> Ad-hoc signing ${APP_BUNDLE}..."
    codesign --force --deep --sign - "${STAGING_BUNDLE}"
else
    echo "==> Non-macOS host detected; copying AppIcon.ppm into Resources (run on macOS for .icns + codesign)."
    cp "${PPM_PATH}" "${RESOURCES_DIR}/AppIcon.ppm"
fi

rm -rf "${APP_BUNDLE}"
mv "${STAGING_BUNDLE}" "${APP_BUNDLE}"
echo "==> Done: ${APP_BUNDLE} (v${APP_VERSION})"

if [[ "${INSTALL}" -eq 1 ]]; then
    TARGET_APP="/Applications/${APP_NAME}.app"
    echo "==> Installing to ${TARGET_APP}..."
    TMP_TARGET="${TARGET_APP}.updating"
    BAK_TARGET="${TARGET_APP}.previous"
    rm -rf "${TMP_TARGET}" "${BAK_TARGET}"
    ditto "${APP_BUNDLE}" "${TMP_TARGET}"
    if [[ -e "${TARGET_APP}" ]]; then
        mv "${TARGET_APP}" "${BAK_TARGET}"
    fi
    if mv "${TMP_TARGET}" "${TARGET_APP}"; then
        rm -rf "${BAK_TARGET}"
        echo "==> Installed: ${TARGET_APP}"
    else
        [[ -e "${BAK_TARGET}" ]] && mv "${BAK_TARGET}" "${TARGET_APP}"
        echo "Failed to install ${TARGET_APP}" >&2
        exit 1
    fi
fi
