#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
export TS_TEST_BINARY="$PWD/target/release/termsense"
export TS_TEST_SCRIPTS="$PWD/scripts"
export TERMSENSE_COLOR=never
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT

if zsh=$(command -v "${TS_TEST_ZSH:-zsh}"); then
    "$zsh" -f -ic '
        source "$TS_TEST_SCRIPTS/terminal-integration.zsh" || exit 11
        termsense_enable "$TS_TEST_BINARY" || exit 12
        termsense_run cat /proc/self/termsense-zsh-missing
        [[ $? == 1 ]] || exit 13
        function command_not_found_handler { return 77; }
        termsense_watch_missing || exit 14
        termsense_zsh_fixture_undefined
        [[ $? == 77 ]] || exit 15
        unfunction command_not_found_handler
        termsense_watch_missing || exit 16
        termsense_zsh_fixture_undefined
        [[ $? == 127 ]] || exit 17
        termsense_disable || exit 18
        ! functions command_not_found_handler >/dev/null 2>&1 || exit 19
    ' >"$tmp/zsh.out" 2>"$tmp/zsh.err"
    grep -Fq 'filesystem.path_missing (not confirmed)' "$tmp/zsh.err"
    grep -Fq 'shell.command_not_found (not confirmed)' "$tmp/zsh.err"
    printf '%s\n' 'Native Zsh integration: PASS'
else
    printf '%s\n' 'Native Zsh integration: SKIP (requires zsh)'
fi

if fish=$(command -v "${TS_TEST_FISH:-fish}"); then
    "$fish" --no-config --private -ic '
        source "$TS_TEST_SCRIPTS/terminal-integration.fish"; or exit 21
        termsense_enable "$TS_TEST_BINARY"; or exit 22
        termsense_run cat /proc/self/termsense-fish-missing
        test $status -eq 1; or exit 23
        termsense_run cat /dev/null; or exit 24
        termsense_disable; or exit 25
        termsense_run cat /dev/null
        test $status -eq 2; or exit 26
    ' >"$tmp/fish.out" 2>"$tmp/fish.err"
    grep -Fq 'filesystem.path_missing (not confirmed)' "$tmp/fish.err"
    printf '%s\n' 'Native Fish integration: PASS'
else
    printf '%s\n' 'Native Fish integration: SKIP (requires fish)'
fi

if command -v script >/dev/null; then
    SHELL=/bin/sh script -qefc \
        '"$TS_TEST_BINARY" run --passthrough -- /bin/sh -c "test -t 0 && test -t 1 && test -t 2 && printf tty-preserved"' \
        /dev/null </dev/null >"$tmp/tty.out"
    grep -Fq 'tty-preserved' "$tmp/tty.out"
    printf '%s\n' 'Interactive passthrough TTY: PASS'
fi
