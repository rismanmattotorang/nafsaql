#!/usr/bin/env bash
# Check a macOS disk image as a user gets it: checksum, signature, version, processor, no library from outside macOS,
# then copy the app out, start it, and see that it starts its own gateway and knowledge store and stays open. Models are not needed.
# Not checked here: Gatekeeper's first-launch refusal (the app is not notarised) and an answer from a real model.
# Usage: scripts/check_desktop_macos.sh dist/Nafs-Aql-<version>-macos-<arch>.dmg   (port 8080 must be free)
set -euo pipefail
DMG=$1; VER=$(grep -m1 '^version' "$(dirname "$0")/../desktop/Cargo.toml" | cut -d'"' -f2)
fail() { echo "FAIL: $*"; exit 1; }
WORK=$(mktemp -d); MNT="$WORK/mnt"; APP="$WORK/Nafs-Aql.app"; PID=""
cleanup() {
  [ -z "$PID" ] || kill "$PID" 2>/dev/null || true
  pkill -f "$WORK/Nafs-Aql.app" 2>/dev/null || true
  hdiutil detach "$MNT" >/dev/null 2>&1 || true
}
trap cleanup EXIT

(cd "$(dirname "$DMG")" && shasum -a 256 -c "$(basename "$DMG").sha256")
hdiutil verify "$DMG" >/dev/null 2>&1 || fail "the disk image does not verify"
mkdir "$MNT"; hdiutil attach "$DMG" -nobrowse -readonly -mountpoint "$MNT" >/dev/null
[ "$(readlink "$MNT/Applications")" = /Applications ] || fail "no Applications link"
cp -R "$MNT/Nafs-Aql.app" "$APP"
codesign --verify --deep --strict "$APP" || fail "signature"
R="$APP/Contents/Resources"
for p in config/nafs-aql.toml learn scripts/fetch_models.sh LICENSE NOTICE SurrealDB-LICENSE.txt AppIcon.icns; do [ -e "$R/$p" ] || fail "missing $p"; done
[ "$(defaults read "$APP/Contents/Info" CFBundleShortVersionString)" = "$VER" ] || fail "Info.plist version"
[ "$("$APP/Contents/MacOS/Nafs-Aql" --version)" = "nafs-aql-desktop $VER" ] || fail "app version"
MIN=$(defaults read "$APP/Contents/Info" LSMinimumSystemVersion)
for b in "$APP/Contents/MacOS/Nafs-Aql" "$R/bin/nafs-gateway" "$R/bin/nafs-smiley-server" "$R/bin/surreal"; do
  echo "$(basename "$b"): $(lipo -archs "$b"), needs macOS $(vtool -show-build "$b" | awk '/minos|version/{print $2; exit}') (Info.plist says $MIN)"
  OUTSIDE=$(otool -L "$b" | tail -n +2 | awk '{print $1}' | grep -vE '^(/usr/lib/|/System/Library/)' || true)
  [ -z "$OUTSIDE" ] || fail "$(basename "$b") needs $OUTSIDE"
done

! curl -s -m 2 http://127.0.0.1:8080/livez >/dev/null || fail "something already answers on port 8080"
export NAFS_DESKTOP_HOME="$WORK/home"; mkdir -p "$NAFS_DESKTOP_HOME"
"$APP/Contents/MacOS/Nafs-Aql" >"$WORK/app.log" 2>&1 & PID=$!
for _ in $(seq 60); do curl -sf -m 2 http://127.0.0.1:8080/healthz >"$WORK/health.json" && break; sleep 1; done
cat "$WORK/app.log"
[ -s "$WORK/health.json" ] || { cat "$NAFS_DESKTOP_HOME"/logs/*.log || true; fail "the bundled gateway did not answer"; }
cat "$WORK/health.json"; echo
grep -q "\"version\":\"$VER\"" "$WORK/health.json" || fail "gateway version"
curl -sf -m 10 http://127.0.0.1:8080/v1/learn/course | grep -q lessons || fail "the Learn course is not served"
curl -sf -m 10 http://127.0.0.1:8080/ | grep -qi '<html' || fail "the Web app is not served"
for _ in $(seq 45); do curl -sf -m 5 http://127.0.0.1:8080/v1/kb/status | grep -q '"reachable":true' && KB=1 && break; sleep 1; done
[ "${KB:-}" = 1 ] || { curl -s -m 5 http://127.0.0.1:8080/v1/kb/status || true; cat "$NAFS_DESKTOP_HOME"/logs/*.log || true; fail "the bundled knowledge store did not start"; }
sleep 10
kill -0 "$PID" 2>/dev/null || { cat "$WORK/app.log"; fail "the app closed by itself"; }
echo "PASS: $(basename "$DMG") installs, starts its gateway and knowledge store and stays open"
