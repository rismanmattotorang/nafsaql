#!/usr/bin/env bash
# Build the Linux packages (Phase 48): the desktop app with the gateway, Smiley Core, the knowledge store (SurrealDB,
# unmodified, with its licence), the configuration and the Learn course.
#   dist/nafs-aql_<version>_<arch>.deb          Debian, Ubuntu, Mint: installs to /opt/nafs-aql with a menu entry
#   dist/Nafs-Aql-<version>-linux-<arch>.tar.gz  any other distribution: unpack, then run ./nafs-aql
# The app starts what it carries when nothing answers on 127.0.0.1:8080. Models (several GB) are not in the package:
# Settings > Models downloads them to ~/.config/nafs-aql/models. Run on the oldest distribution to be supported:
# the C library of the build machine is the oldest the packages run on.
# Usage: scripts/package_desktop_linux.sh [--skip-build]
set -euo pipefail
cd "$(dirname "$0")/.."
[ "$(uname -s)" = Linux ] || { echo "run this on Linux (CI does: .github/workflows/desktop.yml)"; exit 1; }
VER=$(grep -m1 '^version' desktop/Cargo.toml | cut -d'"' -f2)
CORE=$(grep -m1 '^version' rust/Cargo.toml | cut -d'"' -f2)
[ "$VER" = "$CORE" ] || { echo "desktop $VER and workspace $CORE versions differ"; exit 1; }
ARCH=$(uname -m); case "$ARCH" in x86_64) DEB=amd64 ;; aarch64) DEB=arm64 ;; *) echo "unsupported CPU $ARCH"; exit 1 ;; esac
if [ "${1:-}" != "--skip-build" ]; then
  (cd rust && cargo build --release --locked -p nafs-gateway -p nafs-smiley-server)
  (cd desktop && cargo build --release --locked)
fi
scripts/serve_surreal.sh install >/dev/null
NAME="Nafs-Aql-${VER}-linux-${ARCH}"; rm -rf dist/linux; A="dist/linux/$NAME"
mkdir -p "$A"/{bin,config}
install -m755 desktop/target/release/nafs-aql-desktop "$A/nafs-aql"
install -m755 rust/target/release/nafs-gateway rust/target/release/nafs-smiley-server tools/surrealdb/surreal "$A/bin/"
cp config/nafs-aql.toml config/models.manifest.json "$A/config/"
cp -R learn "$A/learn"
cp desktop/packaging/SurrealDB-LICENSE.txt LICENSE NOTICE "$A/"
cp desktop/packaging/icon/app-icon-512.png "$A/nafs-aql.png"
cat > "$A/README.txt" <<TXT
Nafs-Aql ${VER}. Run ./nafs-aql
It needs a desktop (Wayland or X11) with a Vulkan driver, for example the package mesa-vulkan-drivers.
On the first start open Settings, then Models, and download the three models marked "Best fit".
TXT
"$A/nafs-aql" --version
tar -C dist/linux -czf "dist/$NAME.tar.gz" "$NAME"

# The same files as a .deb.
D="dist/linux/deb"; mkdir -p "$D/DEBIAN" "$D/opt" "$D/usr/bin" "$D/usr/share/applications" "$D/usr/share/icons/hicolor/512x512/apps" "$D/usr/share/doc/nafs-aql"
cp -R "$A" "$D/opt/nafs-aql"
ln -s /opt/nafs-aql/nafs-aql "$D/usr/bin/nafs-aql"
cp "$A/nafs-aql.png" "$D/usr/share/icons/hicolor/512x512/apps/nafs-aql.png"
cp LICENSE "$D/usr/share/doc/nafs-aql/copyright"
cat > "$D/usr/share/applications/nafs-aql.desktop" <<TXT
[Desktop Entry]
Type=Application
Name=Nafs-Aql
Comment=Ask your own knowledge packs, with models that run on this computer
Exec=/opt/nafs-aql/nafs-aql
Icon=nafs-aql
Terminal=false
Categories=Office;Education;
StartupWMClass=nafs-aql
TXT
cat > "$D/DEBIAN/control" <<TXT
Package: nafs-aql
Version: ${VER}
Architecture: ${DEB}
Maintainer: Dirac R&D Team <https://dirac.id>
Installed-Size: $(du -sk "$D/opt" | cut -f1)
Depends: libc6 (>= $(ldd --version | head -1 | grep -o '[0-9.]*$')), libfontconfig1, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libwayland-client0, libvulkan1, curl, ca-certificates
Recommends: mesa-vulkan-drivers
Section: utils
Priority: optional
Homepage: https://github.com/rismanmattotorang/nafsaql
Description: Local AI over your own knowledge packs
 Two language models on this computer's processor answer questions about web
 pages, books and documents you collect in knowledge packs.
TXT
dpkg-deb --root-owner-group --build "$D" "dist/nafs-aql_${VER}_${DEB}.deb" >/dev/null
(cd dist && for f in "$NAME.tar.gz" "nafs-aql_${VER}_${DEB}.deb"; do sha256sum "$f" | tee "$f.sha256"; du -h "$f"; done)
