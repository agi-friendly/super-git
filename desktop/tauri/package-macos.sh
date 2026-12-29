#!/bin/sh
set -eu
cd "$(dirname "$0")"
test "$(uname -s)" = "Darwin"
# Bind both launchers and verification to this exact release, even with a
# contributor's custom Cargo target directory or an older local bundle.
(cd web && npm run build)
test "$#" -le 1 || exit 2
# Keep the original opt-in without replacing the regular app.
if [ "${SG_SELECTED_FILES_LAB:-}" = 1 ]; then
    test "$#" -eq 0 || exit 2
    set -- --selected-files-lab
fi
case "${1-}" in
  "")
    unset TAURI_CONFIG
    product="Super Git Log"
    identifier="com.agi-friendly.super-git.readonly"
    release=target/release
    cargo build --release --locked --target-dir target
    ;;
  --primary-logs)
    product="Super Git Primary Quarantine"
    identifier="com.agi-friendly.super-git.primary-quarantine"
    export TAURI_CONFIG="$(cat primary-logs-config.json)"
    out=../../target/primary-logs-build
    release="$out/release"
    cargo build --release --locked --features primary-logs --target-dir "$out"
    ;;
  --manager-branches)
    product="Super Git Branch Manager"
    identifier="com.agi-friendly.super-git.branch-manager"
    export TAURI_CONFIG="$(cat branch-manager-config.json)"
    out=../../target/manager-branches-build
    release="$out/release"
    cargo build --release --locked --features manager-branches --target-dir "$out"
    ;;
  --organizer-changes)
    product="Super Git Work Changes"
    identifier="com.agi-friendly.super-git.work-changes"
    export TAURI_CONFIG="$(cat work-changes-config.json)"
    out=../../target/organizer-changes-build
    release="$out/release"
    cargo build --release --locked --features organizer-changes --target-dir "$out"
    ;;
  --selected-files-lab)
    product="Super Git Selected Practice"
    identifier="com.agi-friendly.super-git.selected-practice"
    export TAURI_CONFIG="$(cat selected-config.json)"
    out=../../target/selected-files-build
    release="$out/release"
    cargo build --release --locked --features selected-files-lab --target-dir "$out"
    ;;
  --fetch-practice)
    product="Super Git Fetch Practice"
    identifier="com.agi-friendly.super-git.fetch-practice"
    export TAURI_CONFIG="$(cat fetch-config.json)"
    out=../../target/fetch-practice-build
    release="$out/release"
    cargo build --release --locked --features fetch-practice --target-dir "$out"
    ;;
  --workspace-write-lab)
    product="Super Git Writer Lab"
    identifier="com.agi-friendly.super-git.writer-lab"
    export TAURI_CONFIG="$(cat writer-config.json)"
    out=../../target/workspace-writer-build
    release="$out/release"
    cargo build --release --locked --features workspace-write-lab --target-dir "$out"
    ;;
  *) echo 'Expected no argument, --primary-logs, --manager-branches, --organizer-changes, --selected-files-lab, --fetch-practice or --workspace-write-lab.' >&2; exit 2 ;;
esac
bundle="$release/bundle/macos/$product.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
install -m 644 ../../docs/licenses/sha1_smol.txt "$bundle/Contents/Resources/sha1_smol.txt"
install -m 755 "$release/super-git-log" "$bundle/Contents/MacOS/super-git-log"
cat > "$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>super-git-log</string>
  <key>CFBundleIdentifier</key><string>$identifier</string>
  <key>CFBundleName</key><string>$product</string>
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
