#!/bin/sh
set -eu

# Resolve all helpers from this checkout so a stale installed CLI cannot
# supply the desktop reader, even when launched from Finder.
cd "$(dirname "$0")/.."
app="target/Super Git Organizer.app/Contents"
helpers="desktop-reader desktop-catalog desktop-changes desktop-commit desktop-stage desktop-locate desktop-history desktop-overview desktop-incoming desktop-fetch desktop-cues desktop-refs desktop-ref-detail desktop-files desktop-ref-locate desktop-checkpoint"
build_helpers() {
    for name in $helpers; do
        set -- "$@" --example "$name"
    done
    cargo build --locked --release -p super-git-core --target-dir target "$@"
}
copy_helpers() {
    mkdir -p "$1"
    for name in $helpers; do
        cp "target/release/examples/$name" "$1/"
    done
}
copy_trial() {
    # A Finder launch has no source checkout or shell working directory.
    mkdir -p "$1/Trial"
    for name in dogfood trial_fixture checkpoint_fixture ref_fixture cue_fixture morning_fixture fixture; do
        cp "desktop/tests/$name.py" "$1/Trial/"
    done
}
build_helpers
copy_trial "$app/Resources"
cp docs/licenses/sha1_smol.txt "$app/Resources/"
copy_helpers "$app/MacOS"
cp desktop/macos/Info.plist "$app/Info.plist"
build_swift() {
    swiftc -parse-as-library -O -swift-version 5 -warnings-as-errors \
        -target "$(uname -m)-apple-macosx13.0" -module-cache-path target/swift-cache \
        desktop/macos/*.swift "$@"
}
build_swift -o "$app/MacOS/SuperGit"
# Seal the complete local bundle, including the packaged example modules.
# Ad hoc signing needs no developer identity, timestamp service or account.
/usr/bin/codesign --force --sign - --timestamp=none "${app%/Contents}"
/usr/bin/codesign --verify --strict --deep "${app%/Contents}"
if [ "${1:-}" = "--tests" ]; then
    copy_helpers target/ui-tests
    copy_trial target/ui-tests
    build_swift -D UI_TESTS desktop/tests/*.swift -o target/ui-tests/Probe
fi
printf '%s\n' "Built target/Super Git Organizer.app"
