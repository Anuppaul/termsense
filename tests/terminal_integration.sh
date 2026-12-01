#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
export TS_TEST_BINARY="$PWD/target/release/termsense"
export TS_TEST_INTEGRATION="$PWD/scripts/terminal-integration.bash"
test -x "$TS_TEST_BINARY"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT

# Run in a disposable interactive shell; no real rc or history file.
if HISTFILE=/dev/null bash --noprofile --norc -ic '
    unset PROMPT_COMMAND
    source "$TS_TEST_INTEGRATION" || exit 11
    termsense_enable "$TS_TEST_BINARY" || exit 12
    termsense_enable "$TS_TEST_BINARY" || exit 13
    [[ ${#PROMPT_COMMAND[@]} == 1 ]] || exit 14
    (exit 42)
    _termsense_prompt
    [[ $? == 42 ]] || exit 15
    true
    _termsense_prompt
    [[ $? == 0 ]] || exit 16
    termsense_watch_cat || exit 17
    cat /proc/self/termsense-fixture-missing-91ab
    [[ $? == 1 ]] || exit 18
    cat /dev/null || exit 19
    termsense_disable || exit 20
    ! declare -F cat >/dev/null || exit 21
    ! declare -p PROMPT_COMMAND >/dev/null 2>&1 || exit 22
' >"$tmp/out" 2>"$tmp/err"; then
    :
else
    rc=$?
    printf 'Bash integration scenario 1 failed: exit %s\n' "$rc" >&2
    cat "$tmp/err" >&2
    exit "$rc"
fi
grep -Fq 'shell exit 42; stderr unavailable' "$tmp/err"
grep -Fq 'filesystem.path_missing (not confirmed)' "$tmp/err"
test "$(grep -c '^TermSense:' "$tmp/err")" -eq 2

if HISTFILE=/dev/null bash --noprofile --norc -ic '
    PROMPT_COMMAND=(":" "true")
    source "$TS_TEST_INTEGRATION" || exit 31
    termsense_enable "$TS_TEST_BINARY" || exit 32
    [[ ${PROMPT_COMMAND[0]} == _termsense_prompt && ${PROMPT_COMMAND[1]} == : && ${PROMPT_COMMAND[2]} == true ]] || exit 33
    alias cat="printf custom"
    if termsense_watch_cat; then exit 34; fi
    alias cat | grep -q custom || exit 35
    termsense_disable || exit 36
    [[ ${#PROMPT_COMMAND[@]} == 2 && ${PROMPT_COMMAND[0]} == : && ${PROMPT_COMMAND[1]} == true ]] || exit 37
    unset PROMPT_COMMAND
    PROMPT_COMMAND=":"
    termsense_enable "$TS_TEST_BINARY" || exit 38
    termsense_disable || exit 39
    [[ $(declare -p PROMPT_COMMAND) == "declare -- PROMPT_COMMAND=\":\"" ]] || exit 40
' >"$tmp/out2" 2>"$tmp/err2"; then
    :
else
    rc=$?
    printf 'Bash integration scenario 2 failed: exit %s\n' "$rc" >&2
    cat "$tmp/err2" >&2
    exit "$rc"
fi
printf '%s\n' 'Interactive Bash integration: PASS'
