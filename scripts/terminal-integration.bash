# Opt-in interactive Bash integration. Source this file, never eval its output.
# No global redirection, DEBUG trap, history access, or persistent logs.
if [[ $- != *i* ]]; then
    return 0
fi

termsense_enable() {
    local binary="${1:-}"
    if [[ -z $binary || $binary != /* || ! -f $binary || ! -x $binary ]]; then
        printf '%s\n' 'TermSense: supply an absolute executable path.' >&2
        return 2
    fi
    if [[ ${_termsense_active:-0} == 1 ]]; then
        return 0
    fi
    # Preserve existing prompt commands, including array order and scalar form.
    # Refuse unusual PROMPT_COMMAND attributes instead of mutating them.
    local declaration
    declaration=$(declare -p PROMPT_COMMAND 2>/dev/null) || declaration=''
    case "$declaration" in
        ''|'declare -- '*|'declare -a '*) ;;
        *) printf '%s\n' 'TermSense: unsupported PROMPT_COMMAND attributes.' >&2; return 2 ;;
    esac
    _termsense_previous_prompt=()
    _termsense_previous_kind=unset
    if [[ $declaration == 'declare -a '* ]]; then
        _termsense_previous_kind=array
        _termsense_previous_prompt=("${PROMPT_COMMAND[@]}")
    elif [[ -n $declaration ]]; then
        _termsense_previous_kind=scalar
        _termsense_previous_prompt=("${PROMPT_COMMAND-}")
    fi
    _termsense_binary=$binary
    _termsense_active=1
    PROMPT_COMMAND=('_termsense_prompt' "${_termsense_previous_prompt[@]}")
}

_termsense_prompt() {
    local rc=$?
    # Status alone cannot identify the failed command or its cause.
    # No inference on expected status 1, interrupts, or ambiguous signals.
    if (( rc >= 2 && rc <= 128 )); then
        if [[ ${TERMSENSE_COLOR:-auto} == always ||
              ( ${TERMSENSE_COLOR:-auto} != never && ! -v NO_COLOR && ${TERM:-} != dumb && -t 2 ) ]]; then
            printf '\033[1;36mTermSense: shell exit %d; stderr unavailable, cause not determined.\033[0m\n' "$rc" >&2
        else
            printf 'TermSense: shell exit %d; stderr unavailable, cause not determined.\n' "$rc" >&2
        fi
    fi
    return "$rc"
}

termsense_disable() {
    if [[ ${_termsense_active:-0} != 1 ]]; then
        return 0
    fi
    # Do not overwrite prompt modifications made by another integration.
    local -a expected=('_termsense_prompt' "${_termsense_previous_prompt[@]}")
    local i
    if [[ ${#PROMPT_COMMAND[@]} != ${#expected[@]} ]]; then
        printf '%s\n' 'TermSense: prompt changed externally; remove hook manually.' >&2
        return 2
    fi
    for i in "${!expected[@]}"; do
        if [[ ${PROMPT_COMMAND[i]-} != "${expected[i]}" ]]; then
            printf '%s\n' 'TermSense: prompt changed externally; remove hook manually.' >&2
            return 2
        fi
    done
    unset PROMPT_COMMAND
    case "$_termsense_previous_kind" in
        array) PROMPT_COMMAND=("${_termsense_previous_prompt[@]}") ;;
        scalar) PROMPT_COMMAND=${_termsense_previous_prompt[0]} ;;
    esac
    termsense_unwatch_files
    termsense_unwatch_cat
    unset _termsense_active _termsense_binary _termsense_previous_prompt _termsense_previous_kind
}

# Optional narrow capture: one ordinary file operand, no options, no stdin.
# Keep all other invocations native. Never replace existing aliases/functions.
termsense_watch_cat() {
    if [[ ${_termsense_active:-0} != 1 ]]; then
        printf '%s\n' 'TermSense: enable integration first.' >&2
        return 2
    fi
    if [[ ${_termsense_cat_owned:-0} == 1 ]]; then return 0; fi
    if alias cat >/dev/null 2>&1 || declare -F cat >/dev/null; then
        printf '%s\n' 'TermSense: existing cat alias/function retained.' >&2
        return 2
    fi
    if ! type -P cat >/dev/null; then return 2; fi
    function cat {
        local executable
        if [[ $# == 1 && $1 != -* && -n $1 && ! -e $1 && ! -L $1 ]] &&
           executable=$(type -P cat) && [[ $executable == /* && -x $_termsense_binary ]]; then
            "$_termsense_binary" run -- "$executable" "$@"
        else
            command cat "$@"
        fi
    }
    _termsense_cat_definition=$(declare -f cat)
    _termsense_cat_owned=1
}

termsense_unwatch_cat() {
    if [[ ${_termsense_cat_owned:-0} == 1 ]]; then
        if [[ $(declare -f cat) == "$_termsense_cat_definition" ]]; then
            unset -f cat
        fi
        unset _termsense_cat_owned _termsense_cat_definition
    fi
}

# Narrow opt-in coverage for common read-only file utilities. No eval, aliases,
# external shell parsing, command retries, or interception of existing paths.
_termsense_read_file() {
    local name=$1 executable
    shift
    if [[ $# == 1 && $1 != -* && -n $1 && ! -e $1 && ! -L $1 ]] &&
       executable=$(type -P "$name") && [[ $executable == /* && -x $_termsense_binary ]]; then
        "$_termsense_binary" run -- "$executable" "$@"
    else
        command "$name" "$@"
    fi
}

termsense_watch_files() {
    if [[ ${_termsense_active:-0} != 1 ]]; then
        printf '%s\n' 'TermSense: enable integration first.' >&2
        return 2
    fi
    if [[ ${_termsense_files_active:-0} == 1 ]]; then return 0; fi
    declare -gA _termsense_file_defs=()
    local name
    for name in head tail stat wc; do
        if alias "$name" >/dev/null 2>&1 || declare -F "$name" >/dev/null ||
           ! type -P "$name" >/dev/null; then
            continue
        fi
        case "$name" in
            head) function head { _termsense_read_file head "$@"; } ;;
            tail) function tail { _termsense_read_file tail "$@"; } ;;
            stat) function stat { _termsense_read_file stat "$@"; } ;;
            wc) function wc { _termsense_read_file wc "$@"; } ;;
        esac
        _termsense_file_defs[$name]=$(declare -f "$name")
    done
    _termsense_files_active=1
}

termsense_unwatch_files() {
    if [[ ${_termsense_files_active:-0} != 1 ]]; then return 0; fi
    local name
    for name in "${!_termsense_file_defs[@]}"; do
        if [[ $(declare -f "$name") == "${_termsense_file_defs[$name]}" ]]; then
            unset -f "$name"
        fi
    done
    unset _termsense_file_defs _termsense_files_active
}
