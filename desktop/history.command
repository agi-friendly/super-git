#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if [ "$#" -gt 1 ] || { [ "$#" -eq 1 ] && [ "$1" != "--check" ]; }; then
    echo "Usage: desktop/history.command [--check]" >&2
    exit 2
fi
demo="$PWD/target/history-walkthrough"
app="$PWD/target/Super Git Incremental.app/Contents/MacOS/SuperGit"
if [ ! -x "$app" ] || { [ ! -f "$demo/prepared" ] && [ ! -x target/ui-tests/Probe ]; }; then
    desktop/build.sh --tests
fi
if [ ! -f "$demo/prepared" ]; then
    # This explicit walkthrough creates real example commits only in a
    # brand-new fixture. Never rebuild over an existing user's demo.
    python3 -B desktop/tests/history_demo.py "$demo"
fi
export HOME="$demo/repos/.home" XDG_CONFIG_HOME="$demo/repos/.home"
export SUPER_GIT_DESKTOP_HOME="$demo/state" SUPER_GIT_HOME="$demo/cli"
export GIT_CONFIG_NOSYSTEM=1 SUPER_GIT_DEMO_ROOT="$demo/repos"
exec "$app" "$@" --history --tabs "$demo/repos/Atlas Review" "$demo/repos/comet" \
    "$demo/repos/beacon" "$demo/repos/atlas"
