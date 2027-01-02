#!/usr/bin/env bash
# Build the macOS installer (Phases 45 and 48): Nafs-Aql.app with the desktop app, the gateway, Smiley Core, the
# knowledge store (SurrealDB, unmodified, with its licence), the configuration and the Learn course inside, packed into a drag-to-Applications disk image.
#   dist/Nafs-Aql-<version>-macos-<arch>.dmg   (+ .sha256)
# The app starts its bundled gateway when nothing answers on 127.0.0.1:8080, and the models it finds in
# ~/Library/Application Support/Nafs-Aql/models (desktop/src/local.rs). Models are not bundled (several GB):
# Settings > Models downloads them there.
# The bundle is signed ad hoc (codesign -s -), not notarised: the first launch is refused, and is then allowed in System
# Settings > Privacy & Security > Open Anyway (on macOS 14 and earlier, right-click > Open also works).
# Usage: scripts/package_desktop_macos.sh [--skip-build]
set -euo pipefail
cd "$(dirname "$0")/.."
VER=$(grep -m1 '^version' desktop/Cargo.toml | cut -d'"' -f2)
CORE=$(grep -m1 '^version' rust/Cargo.toml | cut -d'"' -f2)
[ "$VER" = "$CORE" ] || { echo "desktop $VER and workspace $CORE versions differ"; exit 1; }
ARCH=$(uname -m)
if [ "${1:-}" != "--skip-build" ]; then
  (cd rust && cargo build --release -p nafs-gateway -p nafs-smiley-server)
  (cd desktop && cargo build --release)
fi
APP="dist/macos/Nafs-Aql.app"; C="$APP/Contents"; R="$C/Resources"
rm -rf dist/macos; mkdir -p "$C/MacOS" "$R/bin" "$R/config" "$R/scripts"
cp desktop/target/release/nafs-aql-desktop "$C/MacOS/Nafs-Aql"
cp rust/target/release/nafs-gateway rust/target/release/nafs-smiley-server "$R/bin/"
scripts/serve_surreal.sh install >/dev/null
cp tools/surrealdb/surreal "$R/bin/"; cp desktop/packaging/SurrealDB-LICENSE.txt "$R/"
cp desktop/packaging/macos/AppIcon.icns "$R/"
cp config/nafs-aql.toml config/models.manifest.json config/decide_calibration.json "$R/config/"
cp -R learn "$R/learn"
cp scripts/fetch_models.sh "$R/scripts/"
cp LICENSE NOTICE "$R/" 2>/dev/null || true
cat > "$C/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Nafs-Aql</string>
  <key>CFBundleDisplayName</key><string>Nafs-Aql</string>
  <key>CFBundleIdentifier</key><string>id.dirac.nafs-aql</string>
  <key>CFBundleExecutable</key><string>Nafs-Aql</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VER}</string>
  <key>CFBundleVersion</key><string>${VER}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
  <key>NSHumanReadableCopyright</key><string>Dirac R&amp;D Team, Apache-2.0</string>
</dict></plist>
PLIST
codesign --force --deep -s - "$APP" >/dev/null 2>&1 || echo "note: ad hoc signing failed; the first launch must be allowed in System Settings > Privacy & Security"
"$C/MacOS/Nafs-Aql" --version
mkdir -p dist; DMG="dist/Nafs-Aql-${VER}-macos-${ARCH}.dmg"; rm -f "$DMG"
STAGE=$(mktemp -d); cp -R "$APP" "$STAGE/"; ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "Nafs-Aql ${VER}" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$STAGE"
# The name without its folder, so `shasum -a 256 -c` works beside the downloaded file.
(cd dist && shasum -a 256 "$(basename "$DMG")") | tee "$DMG.sha256"
echo "installer: $DMG ($(du -h "$DMG" | cut -f1))"
