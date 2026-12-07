# Interactive Bash integration. Source this file, never eval its output.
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

termsense_run() {
    if [[ ! -x ${_termsense_binary:-} || $# == 0 ]]; then
        printf '%s\n' 'TermSense: enable integration and supply an external command.' >&2
        return 2
    fi
    "$_termsense_binary" run -- "$@"
}

termsense_auto_start() {
    [[ ${TERMSENSE_BYPASS:-0} != 1 && ${_termsense_active:-0} != 1 ]] || return 0
    [[ ${1:-} == /* && -x $1 && -f $1 ]] || return 0
    _termsense_binary=$1
    _termsense_active=1
    _termsense_automatic=1
    termsense_watch_dev
    termsense_watch_files
    # An existing user alias such as `cat=bat` remains in charge.
    termsense_watch_cat || :
    termsense_watch_cd
    termsense_watch_missing
}

_termsense_prompt() {
    local -a result=( "$?" "${PIPESTATUS[@]}" )
    local rc=${result[0]} stage code
    if [[ ${TERMSENSE_PIPELINE_NOTICE:-never} == always ]] && (( ${#result[@]} > 2 )); then
        for ((stage=1; stage<${#result[@]}; stage++)); do
            code=${result[stage]}
            if (( code >= 2 && code <= 128 )); then
                printf 'TermSense: pipeline stage %d exited %d; stderr unavailable, cause undetermined.\n' "$stage" "$code" >&2
            fi
        done
        return "$rc"
    fi
    # Generic status notices are opt-in: a prompt cannot reliably determine
    # whether a nested command already rendered a diagnosis.
    # Status alone cannot identify the failed command or its cause.
    # No inference on expected status 1, interrupts, or ambiguous signals.
    if [[ ${TERMSENSE_STATUS_NOTICE:-never} == always ]] && (( rc >= 2 && rc <= 128 )); then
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
    if [[ ${_termsense_automatic:-0} != 1 ]]; then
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
    fi
    termsense_unwatch_dev
    termsense_unwatch_missing
    termsense_unwatch_files
    termsense_unwatch_cat
    termsense_unwatch_cd
    unset _termsense_active _termsense_automatic _termsense_binary _termsense_previous_prompt _termsense_previous_kind
}

termsense_watch_cd() {
    [[ ${_termsense_active:-0} == 1 ]] || return 2
    if alias cd >/dev/null 2>&1 || declare -F cd >/dev/null; then return 0; fi
    function cd {
        local rc
        if [[ ${_termsense_automatic:-0} == 1 ]] && ! _termsense_auto_capture; then
            builtin cd "$@"
            return $?
        fi
        if builtin cd "$@"; then
            return 0
        else
            rc=$?
        fi
        if [[ $# == 1 && $1 == /* && -x ${_termsense_binary:-} && ${TERMSENSE_BYPASS:-0} != 1 ]]; then
            if [[ ${_termsense_automatic:-0} == 1 ]]; then
                printf '%s\n' 'TermSense: Could not change directory.' \
                    '  Check that the directory and its parents exist and that you can enter them.' >&2
            elif [[ ! -e $1 && ! -L $1 ]]; then
                printf '%s\n' 'TermSense: possible issue: filesystem.path_missing (not confirmed).' \
                    '  Check the directory and its parent components.' >&2
            fi
        fi
        return "$rc"
    }
    _termsense_cd_definition=$(declare -f cd)
}

termsense_unwatch_cd() {
    if [[ -n ${_termsense_cd_definition:-} && $(declare -f cd) == "$_termsense_cd_definition" ]]; then
        unset -f cd
    fi
    unset _termsense_cd_definition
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
        _termsense_read_file cat "$@"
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
    if [[ ${_termsense_automatic:-0} == 1 ]]; then
        if _termsense_auto_capture && _termsense_file_operand "$name" "$@" &&
           executable=$(type -P "$name") && [[ $executable == /* ]]; then
            TERMSENSE_AUTO_DIAGNOSIS=1 "$_termsense_binary" run -- "$executable" "$@"
        elif [[ $name == ls ]] && _termsense_auto_capture && _termsense_syntax_shape "$name" "$@" &&
             executable=$(type -P "$name") && [[ $executable == /* ]]; then
            "$_termsense_binary" run --automatic-syntax -- "$executable" "$@"
        else
            command "$name" "$@"
        fi
    elif [[ $# == 1 && $1 != -* && -n $1 && ! -e $1 && ! -L $1 && ${TERMSENSE_BYPASS:-0} != 1 ]] &&
       executable=$(type -P "$name") && [[ $executable == /* && -x ${_termsense_binary:-} ]]; then
        "$_termsense_binary" run -- "$executable" "$@"
    else
        command "$name" "$@"
    fi
}

_termsense_file_operand() {
    local name=$1
    shift
    if [[ $name == ls && ${1-} == --color=auto ]]; then shift; fi
    if [[ ${1-} == -- ]]; then shift; fi
    [[ $# == 1 && -n $1 && $1 != -* ]]
}

termsense_watch_files() {
    if [[ ${_termsense_active:-0} != 1 ]]; then
        printf '%s\n' 'TermSense: enable integration first.' >&2
        return 2
    fi
    if [[ ${_termsense_files_active:-0} == 1 ]]; then return 0; fi
    declare -gA _termsense_file_defs=()
    local name alias_definition
    local -a readers=(head tail stat ls)
    if [[ ${_termsense_automatic:-0} != 1 ]]; then readers+=(wc du df); fi
    for name in "${readers[@]}"; do
        if declare -F "$name" >/dev/null || ! type -P "$name" >/dev/null; then
            continue
        fi
        if alias "$name" >/dev/null 2>&1; then
            # The stock self-alias stays defined and already passes an allowed
            # option to ls. Custom aliases keep their original resolution.
            [[ ${_termsense_automatic:-0} == 1 && $name == ls ]] || continue
            alias_definition=$(alias ls)
            [[ $alias_definition == "alias ls='ls --color=auto'" ]] || continue
        fi
        case "$name" in
            head) function head { _termsense_read_file head "$@"; } ;;
            tail) function tail { _termsense_read_file tail "$@"; } ;;
            stat) function stat { _termsense_read_file stat "$@"; } ;;
            wc) function wc { _termsense_read_file wc "$@"; } ;;
            ls) function ls { _termsense_read_file ls "$@"; } ;;
            du) function du { _termsense_read_file du "$@"; } ;;
            df) function df { _termsense_read_file df "$@"; } ;;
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

# Development capture is opt-in, restricted to known invocation shapes.
# Terminal descriptors are required; pipelines/redirection keep native behavior.
_termsense_dev_terminal_ready() {
    [[ -t 0 && -t 1 && -t 2 ]]
}

_termsense_auto_capture() {
    [[ ${TERMSENSE_BYPASS:-0} != 1 && ${TERMSENSE_OUTPUT:-} != quiet &&
       -x ${_termsense_binary:-} && $BASHPID == "$$" ]] && _termsense_dev_terminal_ready
}

_termsense_dev_eligible() {
    local name=$1
    shift
    case "$name" in
        git)
            (( $# <= 18 )) || return 1
            while (($#)); do
                case "$1" in
                    -C) [[ $# -ge 2 ]] || return 1; shift 2 ;;
                    --git-dir=?*|--work-tree=?*) shift ;;
                    --no-pager|--no-optional-locks|--no-replace-objects|--literal-pathspecs) shift ;;
                    *) break ;;
                esac
            done
            [[ ( $# == 1 && $1 == status ) ||
               ( $# == 2 && $1 == status && $2 == --short ) ||
               ( $# == 2 && $1 == rev-parse && $2 == HEAD ) ]]
            ;;
        python|python3)
            [[ ( $# == 2 && $1 == -c ) ||
               ( $# == 1 && $1 != -* && $1 == *.py ) ]]
            ;;
        node)
            [[ ( $# == 2 && $1 == -e ) ||
               ( $# == 1 && $1 != -* && ( $1 == *.js || $1 == *.mjs || $1 == *.cjs ) ) ]]
            ;;
        apt)
            [[ $# == 2 && $1 == show && $2 != -* && -n $2 ]]
            ;;
        cargo)
            [[ $# == 1 && ( $1 == check || $1 == build ) ]]
            ;;
        docker)
            [[ $# == 1 && ( $1 == ps || $1 == version || $1 == info ) ]]
            ;;
        systemctl)
            [[ $# == 3 && $1 == --no-pager && $2 == status && $3 != -* && -n $3 ]]
            ;;
        *) return 1 ;;
    esac
}

_termsense_auto_dev_eligible() {
    case "$1" in
        python|python3)
            [[ $# == 3 && $2 == -c && $3 == 'import '* ]] || return 1
            local module=${3#import }
            [[ -n $module && $module != *[!a-zA-Z0-9_.]* ]]
            ;;
        # A Node script can inspect or take over the terminal.
        node) return 1 ;;
        *) _termsense_dev_eligible "$@" ;;
    esac
}

# Rust validates the full shape before capturing stderr. Keep unrelated and
# potentially interactive forms on the direct shell path.
_termsense_syntax_shape() {
    local name=$1
    shift
    local first=${1-}
    if [[ $name == ls && $first == --color=auto ]]; then shift; first=${1-}; fi
    if [[ $first == --?* && $first != --help && $first != --version &&
          $first != --list && $first != *=* && $# == 1 ]]; then
        return 0
    fi
    case "$name" in
        git) [[ ( $# == 1 && $first == [a-z][a-z]* ) ||
                 ( $# == 3 && $first == -C && $3 == [a-z][a-z]* ) ]] ;;
        cargo|systemctl) [[ $# == 1 && $first == [a-z][a-z]* ]] ;;
        docker) [[ $# == 2 && $first == [a-z][a-z]* && $2 == ls ]] ;;
        *) return 1 ;;
    esac
}

_termsense_dev_command() {
    local name=$1 executable
    shift
    if [[ ${_termsense_automatic:-0} == 1 ]]; then
        if _termsense_auto_capture && _termsense_auto_dev_eligible "$name" "$@" &&
           executable=$(type -P "$name") && [[ $executable == /* ]]; then
            TERMSENSE_AUTO_DIAGNOSIS=1 "$_termsense_binary" run -- "$executable" "$@"
        elif [[ $name != node && $name != apt ]] &&
             _termsense_auto_capture && _termsense_syntax_shape "$name" "$@" &&
             executable=$(type -P "$name") && [[ $executable == /* ]]; then
            "$_termsense_binary" run --automatic-syntax -- "$executable" "$@"
        else
            command "$name" "$@"
        fi
    elif [[ ${_termsense_active:-0} == 1 && -x ${_termsense_binary:-} && ${TERMSENSE_BYPASS:-0} != 1 ]] &&
       _termsense_dev_terminal_ready && _termsense_dev_eligible "$name" "$@" &&
       executable=$(type -P "$name") && [[ $executable == /* ]]; then
        "$_termsense_binary" run -- "$executable" "$@"
    else
        command "$name" "$@"
    fi
}

termsense_watch_dev() {
    if [[ ${_termsense_active:-0} != 1 ]]; then
        printf '%s\n' 'TermSense: enable integration first.' >&2
        return 2
    fi
    if [[ ${_termsense_dev_active:-0} == 1 ]]; then return 0; fi
    declare -gA _termsense_dev_defs=()
    local name
    for name in git python python3 node apt cargo docker systemctl; do
        if alias "$name" >/dev/null 2>&1 || declare -F "$name" >/dev/null ||
           ! type -P "$name" >/dev/null; then
            continue
        fi
        case "$name" in
            git) function git { _termsense_dev_command git "$@"; } ;;
            python) function python { _termsense_dev_command python "$@"; } ;;
            python3) function python3 { _termsense_dev_command python3 "$@"; } ;;
            node) function node { _termsense_dev_command node "$@"; } ;;
            apt) function apt { _termsense_dev_command apt "$@"; } ;;
            cargo) function cargo { _termsense_dev_command cargo "$@"; } ;;
            docker) function docker { _termsense_dev_command docker "$@"; } ;;
            systemctl) function systemctl { _termsense_dev_command systemctl "$@"; } ;;
        esac
        _termsense_dev_defs[$name]=$(declare -f "$name")
    done
    _termsense_dev_active=1
}

termsense_unwatch_dev() {
    if [[ ${_termsense_dev_active:-0} != 1 ]]; then return 0; fi
    local name
    for name in "${!_termsense_dev_defs[@]}"; do
        if [[ $(declare -f "$name") == "${_termsense_dev_defs[$name]}" ]]; then
            unset -f "$name"
        fi
    done
    unset _termsense_dev_defs _termsense_dev_active
}

# This is the stock Ubuntu handler, including its exit status and fallback.
# Body comparison allows composition without evaluating a function definition.
_termsense_ubuntu_missing() {
    if [ -x /usr/lib/command-not-found ]; then
        /usr/lib/command-not-found -- "$1"
        return $?
    elif [ -x /usr/share/command-not-found/command-not-found ]; then
        /usr/share/command-not-found/command-not-found -- "$1"
        return $?
    else
        printf "%s: command not found\n" "$1" >&2
        return 127
    fi
}

_termsense_missing_notice() {
    if [[ ${TERMSENSE_BYPASS:-0} != 1 && ${TERMSENSE_OUTPUT:-} != quiet &&
          -x ${_termsense_binary:-} ]] && _termsense_dev_terminal_ready; then
        # Expanded arguments go to the local diagnostic, never to providers.
        # Keep stdin/stdout/stderr on the TTY for consent and progress.
        if ! "$_termsense_binary" shell-missing -- "$@"; then
            printf '%s\n' 'TermSense: Command not found.' \
                '  Check the spelling, PATH and whether the command is installed.' >&2
        fi
    fi
}

termsense_watch_missing() {
    if [[ ${_termsense_active:-0} != 1 ]]; then return 2; fi
    if [[ ${_termsense_missing_owned:-0} == 1 ]]; then return 0; fi
    if [[ ${_termsense_automatic:-0} == 1 ]]; then
        _termsense_watch_missing_auto
        return
    fi
    if declare -F command_not_found_handle >/dev/null; then
        return 0
    fi
    function command_not_found_handle {
        printf 'bash: %q: command not found\n' "${1:-}" >&2
        if [[ ${TERMSENSE_COLOR:-auto} == always ||
              ( ${TERMSENSE_COLOR:-auto} != never && ! -v NO_COLOR && ${TERM:-} != dumb && -t 2 ) ]]; then
            printf '\033[1;36mTermSense: possible issue: shell.command_not_found (not confirmed).\033[0m\n\033[36m  Check command spelling, installation and PATH.\033[0m\n' >&2
        else
            printf '%s\n' 'TermSense: possible issue: shell.command_not_found (not confirmed).' \
                '  Check command spelling, installation and PATH.' >&2
        fi
        return 127
    }
    _termsense_missing_definition=$(declare -f command_not_found_handle)
    _termsense_missing_owned=1
}

_termsense_watch_missing_auto() {
    local original stock
    original=$(declare -f command_not_found_handle) || original=
    stock=$(declare -f _termsense_ubuntu_missing)
    if [[ -n $original ]]; then
        [[ ${original#*$'\n'} == "${stock#*$'\n'}" ]] || return 0
        _termsense_missing_ubuntu=1
        function command_not_found_handle {
            # The distro handler calls absolute executables. On an unexpected
            # nested lookup, leave it to the native diagnostic and status.
            local rc
            if [[ ${_termsense_missing_in_progress:-0} == 1 ]]; then
                printf 'bash: %q: command not found\n' "$1" >&2
                return 127
            fi
            local _termsense_missing_in_progress=1
            if _termsense_ubuntu_missing "$@"; then rc=0; else rc=$?; fi
            _termsense_missing_notice "$@"
            return "$rc"
        }
    else
        function command_not_found_handle {
            printf 'bash: %q: command not found\n' "$1" >&2
            _termsense_missing_notice "$@"
            return 127
        }
    fi
    _termsense_missing_definition=$(declare -f command_not_found_handle)
    _termsense_missing_owned=1
}

termsense_unwatch_missing() {
    if [[ ${_termsense_missing_owned:-0} != 1 ]]; then return 0; fi
    if [[ $(declare -f command_not_found_handle) == "$_termsense_missing_definition" ]]; then
        if [[ ${_termsense_missing_ubuntu:-0} == 1 ]]; then
            # Restore the exact known body. Other handler bodies are untouched.
            function command_not_found_handle {
                if [ -x /usr/lib/command-not-found ]; then
                    /usr/lib/command-not-found -- "$1"
                    return $?
                elif [ -x /usr/share/command-not-found/command-not-found ]; then
                    /usr/share/command-not-found/command-not-found -- "$1"
                    return $?
                else
                    printf "%s: command not found\n" "$1" >&2
                    return 127
                fi
            }
        else
            unset -f command_not_found_handle
        fi
    fi
    unset _termsense_missing_owned _termsense_missing_definition _termsense_missing_ubuntu
}
