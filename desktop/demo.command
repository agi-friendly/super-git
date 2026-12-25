#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
if [ "$#" -gt 1 ] || { [ "$#" -eq 1 ] && [ "$1" != "--check" ]; }; then
    echo "Usage: desktop/demo.command [--check]" >&2
    exit 2
fi
app="$PWD/target/Super Git Drafts.app/Contents/MacOS/SuperGit"
if [ ! -x "$app" ]; then
    desktop/build.sh
fi

demo="$PWD/target/desktop-demo"
if [ ! -f "$demo/repos/expected.json" ]; then
    python3 -B desktop/tests/fixture.py create "$demo/repos"
fi
export HOME="$demo/repos/.home" XDG_CONFIG_HOME="$demo/repos/.home"
export SUPER_GIT_DESKTOP_HOME="$demo/state" SUPER_GIT_HOME="$demo/cli"
export GIT_CONFIG_NOSYSTEM=1
exec "$app" "$@" --tabs "$demo/repos/atlas" "$demo/repos/comet" \
    "$demo/repos/Atlas Review" "$demo/repos/Atlas Notes"
