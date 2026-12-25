#!/bin/sh
set -eu

# Resolve both executables from this checkout so a stale installed CLI cannot
# supply the desktop reader, even when launched from Finder.
cd "$(dirname "$0")/.."
app="target/Super Git Commit.app/Contents"
cargo build --locked --release -p super-git-core --example desktop-reader --example desktop-commit --target-dir target
mkdir -p "$app/MacOS"
cp desktop/macos/Info.plist "$app/Info.plist"
cp target/release/examples/desktop-reader target/release/examples/desktop-commit "$app/MacOS/"
build_swift() {
    swiftc -parse-as-library -O -swift-version 5 -warnings-as-errors \
        -target "$(uname -m)-apple-macosx13.0" -module-cache-path target/swift-cache \
        desktop/macos/*.swift "$@"
}
build_swift -o "$app/MacOS/SuperGit"
if [ "${1:-}" = "--tests" ]; then
    mkdir -p target/ui-tests
    cp "$app/MacOS/desktop-reader" "$app/MacOS/desktop-commit" target/ui-tests/
    build_swift -D UI_TESTS desktop/tests/Probe.swift -o target/ui-tests/Probe
fi
printf '%s\n' "Built target/Super Git Commit.app"
