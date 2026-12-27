#!/usr/bin/env bash
# Run in the hosted runner's empty temp directory before test isolation.
# Never invoke LFS, print config values or expose diagnostic paths.
set -euo pipefail
# Even Git's version command may parse a malformed system config.
if version=$(GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null git --version 2>/dev/null) &&
    [[ $version =~ ^git[[:space:]]version[[:space:]]([0-9]+(\.[0-9]+)+) ]]; then
    printf 'Git version %s\n' "${BASH_REMATCH[1]}"
else
    echo 'Git version unknown'
fi
if [[ ${ImageVersion:-} =~ ^[0-9.]+$ ]]; then
    printf 'Runner image version %s\n' "$ImageVersion"
fi
if command -v git-lfs >/dev/null; then
    echo 'git-lfs on PATH: yes'
else
    echo 'git-lfs on PATH: no'
fi

# Ask for effective keys with scope in one pass. A separate --global query
# can miss the XDG file when a second global config exists under HOME.
status=0
keys=$(git config --includes --show-scope --name-only --get-regexp \
    '^filter\.lfs\.(clean|smudge|process)$' 2>&1) || status=$?
system=no
global=no
effective=no
if [[ $status == 0 && -n $keys ]]; then
    while read -r scope key; do
        if [[ ! $key =~ ^filter\.lfs\.(clean|smudge|process)$ ]]; then
            effective=unknown
            break
        fi
        effective=yes
        case "$scope" in
            system) system=yes ;;
            global) global=yes ;;
            command) ;;
            *) effective=unknown; break ;;
        esac
    done <<< "$keys"
elif [[ $status != 1 || -n $keys ]]; then
    effective=unknown
fi
if [[ $effective == unknown ]]; then
    system=unknown
    global=unknown
fi
printf 'Git LFS conversion keys: system=%s global=%s effective=%s\n' "$system" "$global" "$effective"
