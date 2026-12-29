#!/bin/sh
set -eu
export PATH=/usr/bin
exec /usr/bin/python3 -IB "$(/usr/bin/dirname "$0")/stage_practice.py" "$@"
