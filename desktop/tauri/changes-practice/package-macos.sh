#!/bin/sh
set -eu
umask 077
cd "$(dirname "$0")"
test "$#" -eq 0
test "$(uname -s)" = Darwin
unset TAURI_CONFIG
node web/build.mjs
target=../../../target/changes-practice-build
cargo build --locked --offline --release --target-dir "$target"
app="$target/release/bundle/macos/Super Git Changes Practice.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 644 ../../../docs/licenses/sha1_smol.txt "$app/Contents/Resources/"
install -m 755 "$target/release/super-git-changes-practice" "$app/Contents/MacOS/"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>super-git-changes-practice</string>
  <key>CFBundleIdentifier</key><string>com.agi-friendly.super-git.changes-practice</string>
  <key>CFBundleName</key><string>Super Git Changes Practice</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --deep "$app"
printf '%s\n' "$app/Contents/MacOS/super-git-changes-practice"
