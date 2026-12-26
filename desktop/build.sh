#!/bin/sh
set -eu

# Resolve all helpers from this checkout so a stale installed CLI cannot
# supply the desktop reader, even when launched from Finder.
cd "$(dirname "$0")/.."
app="target/Super Git Review.app/Contents"
helpers="desktop-reader desktop-commit desktop-stage desktop-locate desktop-history desktop-overview desktop-incoming desktop-fetch desktop-cues desktop-refs desktop-ref-detail desktop-ref-locate desktop-checkpoint"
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
build_helpers
copy_helpers "$app/MacOS"
cp desktop/macos/Info.plist "$app/Info.plist"
build_swift() {
    swiftc -parse-as-library -O -swift-version 5 -warnings-as-errors \
        -target "$(uname -m)-apple-macosx13.0" -module-cache-path target/swift-cache \
        desktop/macos/*.swift "$@"
}
build_swift -o "$app/MacOS/SuperGit"
if [ "${1:-}" = "--tests" ]; then
    copy_helpers target/ui-tests
    build_swift -D UI_TESTS desktop/tests/*.swift -o target/ui-tests/Probe
fi
printf '%s\n' "Built target/Super Git Review.app"
