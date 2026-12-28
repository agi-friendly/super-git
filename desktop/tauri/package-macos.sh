#!/bin/sh
set -eu
cd "$(dirname "$0")"
test "$(uname -s)" = "Darwin"
# Bind both launchers and verification to this exact release, even with a
# contributor's custom Cargo target directory or an older local bundle.
(cd web && npm run build)
if [ "${SG_SELECTED_FILES_LAB:-}" = 1 ]; then
    cargo build --release --locked --target-dir target --features selected-files-lab
else
    cargo build --release --locked --target-dir target
fi
release=target/release
bundle="$release/bundle/macos/Super Git Log.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
install -m 644 ../../docs/licenses/sha1_smol.txt "$bundle/Contents/Resources/sha1_smol.txt"
install -m 755 "$release/super-git-log" "$bundle/Contents/MacOS/super-git-log"
cat > "$bundle/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>super-git-log</string>
  <key>CFBundleIdentifier</key><string>com.agi-friendly.super-git.readonly</string>
  <key>CFBundleName</key><string>Super Git Log</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
plutil -lint "$bundle/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$bundle"
codesign --verify --strict "$bundle"
printf '%s\n' "$bundle/Contents/MacOS/super-git-log"
