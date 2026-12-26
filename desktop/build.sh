#!/bin/sh
set -eu

# Resolve all helpers from this checkout so a stale installed CLI cannot
# supply the desktop reader, even when launched from Finder.
cd "$(dirname "$0")/.."
app="target/Super Git History.app/Contents"
cargo build --locked --release -p super-git-core --example desktop-reader --example desktop-commit --example desktop-stage --example desktop-locate --example desktop-history --target-dir target
mkdir -p "$app/MacOS"
cp desktop/macos/Info.plist "$app/Info.plist"
cp target/release/examples/desktop-reader target/release/examples/desktop-commit target/release/examples/desktop-stage target/release/examples/desktop-locate target/release/examples/desktop-history "$app/MacOS/"
build_swift() {
    swiftc -parse-as-library -O -swift-version 5 -warnings-as-errors \
        -target "$(uname -m)-apple-macosx13.0" -module-cache-path target/swift-cache \
        desktop/macos/*.swift "$@"
}
build_swift -o "$app/MacOS/SuperGit"
if [ "${1:-}" = "--tests" ]; then
    mkdir -p target/ui-tests
    cp "$app/MacOS/desktop-reader" "$app/MacOS/desktop-commit" "$app/MacOS/desktop-stage" "$app/MacOS/desktop-locate" "$app/MacOS/desktop-history" target/ui-tests/
    build_swift -D UI_TESTS desktop/tests/Probe.swift desktop/tests/LinkProbe.swift desktop/tests/WorkProbe.swift desktop/tests/HistoryProbe.swift -o target/ui-tests/Probe
fi
printf '%s\n' "Built target/Super Git History.app"
