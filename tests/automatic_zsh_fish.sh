#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
export TS_ADAPTERS="$PWD/scripts"
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
export TS_CAPTURE_LOG="$tmp/captures"
export TS_BACKGROUND_LOG="$tmp/background"
export TS_BINARY="$tmp/termsense"
export TS_MISSING="$tmp/absent"
export TERM=dumb SHELL=/bin/sh

cat > "$TS_BINARY" <<'SH'
#!/bin/sh
if [ "$1" = shell-missing ] && [ "$2" = -- ] && [ "$3" = termsense_shell_fixture_unknown_7481 ]; then
    printf '%s\n' 'TermSense: Command not found.' >&2
    exit 0
fi
[ "$TERMSENSE_AUTO_DIAGNOSIS" = 1 ] && [ "$1" = run ] && [ "$2" = -- ] || exit 99
shift 2
printf '%s\n' "${1##*/}" >> "$TS_CAPTURE_LOG"
exec "$@"
SH
chmod +x "$TS_BINARY"

for name in zsh fish; do
    if ! shell=$(command -v "$name"); then
        printf 'Automatic %s integration: SKIP (shell unavailable)\n' "$name"
        continue
    fi
    export TS_ADAPTER="$TS_ADAPTERS/terminal-integration.$name"
    : > "$TS_CAPTURE_LOG"
    : > "$TS_BACKGROUND_LOG"
    if [[ $name == zsh ]]; then
        startup='-f'
        return_status='printf "RC=%s\n" "$?"'
        substitute='printf "%s\n" "$(cat "$TS_MISSING")"'
        existing='function python { printf "%s\n" untouched-python; }'
        replacement='function head { printf "%s\n" untouched-head; }'
        clear_bypass='unset TERMSENSE_BYPASS'
    else
        startup='--no-config --private'
        return_status='printf "RC=%s\n" "$status"'
        substitute='printf "%s\n" (cat "$TS_MISSING")'
        existing='function python; printf "%s\n" untouched-python; end'
        replacement='function head; printf "%s\n" untouched-head; end'
        clear_bypass='set -e TERMSENSE_BYPASS'
    fi
    {
        printf '%s\n' 'source "$TS_ADAPTER"' "$existing" 'termsense_auto_start "$TS_BINARY"' 'termsense_auto_start "$TS_BINARY"'
        printf '%s\n' 'git -C /tmp status' 'git --no-pager --work-tree /tmp -C /tmp status --short'
        printf '%s\n' 'python3 -c "import termsense_fixture_unavailable"' 'python3 -c "print(12345)"'
        printf '%s\n' 'python -c "import termsense_fixture_unavailable"'
        printf '%s\n' 'ls "$TS_MISSING"' 'cat "$TS_MISSING"' 'stat "$TS_MISSING"' 'head "$TS_MISSING"' 'tail "$TS_MISSING"'
        printf '%s\n' 'cd "$TS_MISSING"' "$return_status"
        printf '%s\n' 'termsense_shell_fixture_unknown_7481' "$return_status"
        printf '%s\n' 'TERMSENSE_OUTPUT=quiet cat "$TS_MISSING"' 'TERMSENSE_OUTPUT=quiet cd "$TS_MISSING"'
        printf '%s\n' 'TERMSENSE_OUTPUT=quiet termsense_shell_fixture_unknown_7481'
        printf '%s\n' 'TERMSENSE_BYPASS=1 cat "$TS_MISSING"' 'cat "$TS_MISSING" 2>/dev/null'
        printf '%s\n' 'cat "$TS_MISSING" | command cat' 'cat "$TS_MISSING" &' 'wait' "$substitute"
        cat <<'COMMANDS'
python3 -c 'import os,pathlib; pathlib.Path(os.environ["TS_BACKGROUND_LOG"]).write_text(str(os.getpgrp() != os.tcgetpgrp(0)))' &
wait
COMMANDS
        printf '%s\n' 'command mv "$TS_BINARY" "$TS_BINARY.disabled"' 'cat "$TS_MISSING"' "$return_status"
        printf '%s\n' 'command mv "$TS_BINARY.disabled" "$TS_BINARY"' "$replacement" 'termsense_disable'
        printf '%s\n' 'head "$TS_MISSING"' 'cat "$TS_MISSING"' 'cd "$TS_MISSING"'
        printf '%s\n' 'termsense_shell_fixture_unknown_7481' "$return_status" 'exit 0'
    } | script -qefc "stty -echo; $shell $startup" /dev/null > "$tmp/$name.log"
    printf '%s\n' git git python3 ls cat stat head tail > "$tmp/expected"
    diff -u "$tmp/expected" "$TS_CAPTURE_LOG"
    [[ $(<"$TS_BACKGROUND_LOG") == True ]]
    tr -d '\r' < "$tmp/$name.log" > "$tmp/$name.lines"
    [[ $(grep -Ec '(^| )RC=1$' "$tmp/$name.lines") == 2 ]]
    [[ $(grep -Ec '(^| )RC=127$' "$tmp/$name.lines") == 2 ]]
    [[ $(grep -Fc 'TermSense: The shell could not enter the directory.' "$tmp/$name.lines") == 1 ]]
    [[ $(grep -Fc 'TermSense: Command not found.' "$tmp/$name.lines") == 1 ]]
    grep -Eq '(^| )untouched-python$' "$tmp/$name.lines"
    grep -Eq '(^| )untouched-head$' "$tmp/$name.lines"

    : > "$TS_CAPTURE_LOG"
    {
        printf '%s\n' 'source "$TS_ADAPTER"' 'termsense_auto_start "$TS_BINARY"' "$clear_bypass"
        printf '%s\n' 'cat "$TS_MISSING"' 'cd "$TS_MISSING"' 'termsense_shell_fixture_unknown_7481' 'exit 0'
    } | TERMSENSE_BYPASS=1 script -qefc "stty -echo; $shell $startup" /dev/null > "$tmp/$name-bypass.log"
    [[ ! -s $TS_CAPTURE_LOG ]]
    ! grep -Fq 'TermSense:' "$tmp/$name-bypass.log"
    printf 'Automatic %s integration: PASS\n' "$name"
done
