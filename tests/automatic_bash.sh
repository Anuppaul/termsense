#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
scratch=$(mktemp -d)
trap 'rmdir "$scratch"' EXIT
export TS_ADAPTER="$PWD/scripts/terminal-integration.bash"
export TS_EXECUTABLE="$PWD/target/release/termsense"
export TS_EMPTY="$scratch"
test -x "$TS_EXECUTABLE"
script -qefc 'bash --noprofile --norc -ic '"'"'
    export LC_ALL=C TERMSENSE_STATUS_NOTICE=always TERMSENSE_RESEARCH_OFFLINE=1
    PROMPT_COMMAND=:
    source "$TS_ADAPTER" || exit 11
    termsense_auto_start "$TS_EXECUTABLE" || exit 12
    termsense_auto_start "$TS_EXECUTABLE" || exit 13
    [[ $PROMPT_COMMAND == : ]] || exit 14
    _termsense_dev_eligible git -C /tmp status || exit 15
    ! _termsense_dev_eligible git -c core.pager=custom status || exit 16
    git -C "$TS_EMPTY" status
    [[ $? == 128 ]] || exit 17
    TERMSENSE_BYPASS=1 git -C "$TS_EMPTY" status
    [[ $? == 128 ]] || exit 18
    git -C "$TS_EMPTY" status 2>&1 | grep -F "not a git repository" >/dev/null
    [[ ${PIPESTATUS[0]} == 128 ]] || exit 19
    termsense_disable || exit 20
    ! declare -F git >/dev/null || exit 21
    [[ $PROMPT_COMMAND == : ]] || exit 22
'"'"'' /dev/null </dev/null | awk '
    /not a git repository/ {native++}
    /TermSense/ {diagnostics++}
    {print}
    END {exit !(native == 2 && diagnostics == 1)}
'
