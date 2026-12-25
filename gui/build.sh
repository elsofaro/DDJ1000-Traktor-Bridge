#!/bin/bash
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
BRIDGE="${1:-$HERE/../build/ddj1000-bridge-1.1}"
APP="${2:-$HERE/DDJ-1000 Bridge.app}"
test -x "$BRIDGE"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
SDK="$(xcrun --show-sdk-path)"
for arch in arm64 x86_64; do
  # Recent Apple Silicon-only CLT no longer ships Intel compatibility archives
  # for deployments before the Swift concurrency runtime became system-provided.
  MIN_VERSION=11.0
  if [[ "$arch" == "x86_64" ]]; then MIN_VERSION=13.0; fi
  xcrun swiftc -O -sdk "$SDK" -target "${arch}-apple-macos${MIN_VERSION}" \
    "$HERE/src/App.swift" -o "$WORK/DDJ1000Bridge-$arch"
done
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create "$WORK/DDJ1000Bridge-arm64" "$WORK/DDJ1000Bridge-x86_64" -output "$APP/Contents/MacOS/DDJ1000Bridge"
cp "$BRIDGE" "$APP/Contents/Resources/ddj1000-bridge-1.1"
chmod +x "$APP/Contents/MacOS/DDJ1000Bridge" "$APP/Contents/Resources/ddj1000-bridge-1.1"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>DDJ-1000 Bridge</string>
  <key>CFBundleDisplayName</key><string>DDJ-1000 Bridge</string>
  <key>CFBundleIdentifier</key><string>org.ddj1000.traktor.bridge</string>
  <key>CFBundleExecutable</key><string>DDJ1000Bridge</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>1.1</string>
  <key>CFBundleVersion</key><string>1.1</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSMinimumSystemVersionByArchitecture</key><dict><key>arm64</key><string>11.0</string><key>x86_64</key><string>13.0</string></dict>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$APP/Contents/Info.plist"
codesign --force --sign - "$APP/Contents/Resources/ddj1000-bridge-1.1"
codesign --force --sign - "$APP"
codesign --verify --deep --strict "$APP"
lipo -info "$APP/Contents/MacOS/DDJ1000Bridge"
lipo -info "$APP/Contents/Resources/ddj1000-bridge-1.1"
"$APP/Contents/MacOS/DDJ1000Bridge" --self-test
printf 'Built and checked: %s\n' "$APP"
