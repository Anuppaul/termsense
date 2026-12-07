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
    unset TERMSENSE_STATUS_NOTICE
    (exit 100)
    _termsense_prompt
    [[ $? == 100 ]] || exit 15
    TERMSENSE_STATUS_NOTICE=always
    (exit 42)
    _termsense_prompt
    [[ $? == 42 ]] || exit 15
    unset TERMSENSE_STATUS_NOTICE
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
! grep -Fq 'shell exit 100;' "$tmp/err"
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
# Verify the expanded shell policy with no network calls or real package operations.
# The test shell is redirected, so developer capture must bypass the Rust wrapper.
if HISTFILE=/dev/null bash --noprofile --norc -ic '
    unset PROMPT_COMMAND
    source "$TS_TEST_INTEGRATION" || exit 51
    termsense_enable "$TS_TEST_BINARY" || exit 52
    _termsense_dev_eligible git status || exit 53
    _termsense_dev_eligible python3 -c "pass" || exit 54
    _termsense_dev_eligible node -e "0" || exit 55
    _termsense_dev_eligible apt show fixture || exit 56
    _termsense_dev_eligible docker ps || exit 57
    _termsense_dev_eligible systemctl --no-pager status fixture.service || exit 58
    if _termsense_dev_eligible git push || _termsense_dev_eligible apt install fixture ||
       _termsense_dev_eligible python3 || _termsense_dev_eligible node ||
       _termsense_dev_eligible docker run fixture || _termsense_dev_eligible systemctl restart fixture; then
        exit 59
    fi
    if _termsense_dev_terminal_ready; then exit 60; fi
    termsense_watch_files || exit 61
    for name in head tail stat wc ls du df; do
        command "$name" /proc/self/termsense-fixture-missing-91ab 2>/dev/null
        native_rc=$?
        "$name" /proc/self/termsense-fixture-missing-91ab
        [[ $? == "$native_rc" ]] || exit 62
    done
    function git { printf "existing git\n"; }
    termsense_watch_dev || exit 63
    termsense_watch_dev || exit 64
    [[ $(git status) == "existing git" ]] || exit 65
    function command_not_found_handle { return 77; }
    termsense_watch_missing || exit 66
    command_not_found_handle fixture
    [[ $? == 77 ]] || exit 67
    unset -f command_not_found_handle
    termsense_watch_missing || exit 68
    command_not_found_handle fixture
    [[ $? == 127 ]] || exit 69
    termsense_disable || exit 70
    [[ $(git status) == "existing git" ]] || exit 71
    ! declare -F command_not_found_handle >/dev/null || exit 72
    for name in head tail stat wc ls du df python python3 node apt docker systemctl; do
        ! declare -F "$name" >/dev/null || exit 73
    done
' >"$tmp/out3" 2>"$tmp/err3"; then
    :
else
    rc=$?
    printf 'Bash integration scenario 3 failed: exit %s\n' "$rc" >&2
    cat "$tmp/err3" >&2
    exit "$rc"
fi
test "$(grep -c 'filesystem.path_missing (not confirmed)' "$tmp/err3")" -eq 6
grep -Fq 'TermSense: The command could not locate the requested path' "$tmp/err3"
grep -Fq 'shell.command_not_found (not confirmed)' "$tmp/err3"

HISTFILE=/dev/null TERMSENSE_COLOR=never bash --noprofile --norc -ic '
    source "$TS_TEST_INTEGRATION" || exit 91
    termsense_enable "$TS_TEST_BINARY" || exit 92
    function cd { return 76; }
    termsense_watch_cd || exit 93
    cd /; [[ $? == 76 ]] || exit 94
    unset -f cd
    termsense_watch_cd || exit 95
    cd / || exit 96
    [[ $PWD == / ]] || exit 97
    cd /proc/self/termsense-cd-fixture-missing
    [[ $? == 1 && $PWD == / ]] || exit 98
    termsense_disable || exit 99
    ! declare -F cd >/dev/null || exit 100
' >"$tmp/out4" 2>"$tmp/err4" || { cat "$tmp/err4" >&2; exit 1; }
grep -Fq 'filesystem.path_missing (not confirmed)' "$tmp/err4"

HISTFILE=/dev/null TERMSENSE_COLOR=never bash --noprofile --norc -ic '
    source "$TS_TEST_INTEGRATION" || exit 101
    termsense_enable "$TS_TEST_BINARY" || exit 102
    TERMSENSE_PIPELINE_NOTICE=always
    (exit 7) | true
    _termsense_prompt
    [[ $? == 0 ]] || exit 103
    set -o pipefail
    true | (exit 8)
    _termsense_prompt
    [[ $? == 8 ]] || exit 104
    (exit 1) | true
    _termsense_prompt
    [[ $? == 1 ]] || exit 105
    result=$(termsense_run /bin/false && printf bad || printf expected)
    [[ $result == expected ]] || exit 106
    result=$(termsense_run /bin/true && printf expected || printf bad)
    [[ $result == expected ]] || exit 107
    termsense_run /bin/sh -c "exit 19" &
    child=$!
    wait "$child"
    [[ $? == 19 ]] || exit 108
    termsense_disable || exit 109
' >"$tmp/out5" 2>"$tmp/err5" || { cat "$tmp/err5" >&2; exit 1; }
grep -Fq 'pipeline stage 1 exited 7' "$tmp/err5"
grep -Fq 'pipeline stage 2 exited 8' "$tmp/err5"
test "$(grep -c 'pipeline stage' "$tmp/err5")" -eq 2

# Real TTY path: Git and Python failures, without touching a user repository.
if command -v script >/dev/null && command -v git >/dev/null && command -v python3 >/dev/null; then
    mkdir "$tmp/empty"
    export TS_TEST_EMPTY="$tmp/empty"
    if SHELL=/bin/sh HISTFILE=/dev/null TERMSENSE_COLOR=never script -qefc \
        'bash --noprofile --norc -ic '"'"'
            unset PROMPT_COMMAND GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR
            export LC_ALL=C
            source "$TS_TEST_INTEGRATION" || exit 81
            termsense_enable "$TS_TEST_BINARY" || exit 82
            termsense_watch_dev || exit 83
            cd "$TS_TEST_EMPTY" || exit 84
            git status
            [[ $? == 128 ]] || exit 85
            python3 -c "int(\"fixture\")"
            [[ $? == 1 ]] || exit 86
            python3 -c "print(123)"
            [[ $? == 0 ]] || exit 87
            termsense_disable || exit 88
        '"'"'' /dev/null </dev/null >"$tmp/tty" 2>&1; then
        :
    else
        rc=$?
        cat "$tmp/tty" >&2
        exit "$rc"
    fi
    grep -Fq 'git.repository_missing (not confirmed)' "$tmp/tty"
    grep -Fq 'python.value_error (not confirmed)' "$tmp/tty"
    test "$(grep -c 'TermSense: possible issue:' "$tmp/tty")" -eq 2
    printf '%s\n' 'Developer-command real TTY capture: PASS'
else
    printf '%s\n' 'Developer-command real TTY capture: SKIP (requires script, git, python3)'
fi
printf '%s\n' 'Interactive Bash integration: PASS'
