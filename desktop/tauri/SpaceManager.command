#!/bin/sh
set -eu
exec "$(dirname "$0")/ManagerPractice.command" --selected-files "$@"
