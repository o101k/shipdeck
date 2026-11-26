#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_NAME="SquadDeck"
APP_BUNDLE="${ROOT_DIR}/dist/${APP_NAME}.app"
CONTENTS_DIR="${APP_BUNDLE}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"

cd "${ROOT_DIR}"

echo "==> Building release binary..."
cargo build --release

echo "==> Assembling ${APP_BUNDLE}..."
rm -rf "${APP_BUNDLE}"
mkdir -p "${MACOS_DIR}" "${RESOURCES_DIR}"

cp "${ROOT_DIR}/target/release/squaddeck" "${MACOS_DIR}/squaddeck"
chmod +x "${MACOS_DIR}/squaddeck"

cat > "${CONTENTS_DIR}/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>SquadDeck</string>
    <key>CFBundleDisplayName</key>
    <string>SquadDeck</string>
    <key>CFBundleIdentifier</key>
    <string>dev.o101k.squaddeck</string>
    <key>CFBundleExecutable</key>
    <string>squaddeck</string>
    <key>CFBundleVersion</key>
    <string>0.1.0</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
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

TMP_ICON_DIR="$(mktemp -d)"
trap 'rm -rf "${TMP_ICON_DIR}"' EXIT

PPM_PATH="${TMP_ICON_DIR}/AppIcon.ppm"
"${MACOS_DIR}/squaddeck" --export-icon "${PPM_PATH}"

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
    codesign --force --deep --sign - "${APP_BUNDLE}"
else
    echo "==> Non-macOS host detected; copying AppIcon.ppm into Resources (run on macOS for .icns + codesign)."
    cp "${PPM_PATH}" "${RESOURCES_DIR}/AppIcon.ppm"
fi

echo "==> Done: ${APP_BUNDLE}"
