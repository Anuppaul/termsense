# Selective interactive Zsh integration. Source this file instead of evaluating it.
[[ -o interactive ]] || return 0

termsense_enable() {
    if [[ $# != 1 || $1 != /* || ! -f $1 || ! -x $1 ]]; then
        printf '%s\n' 'TermSense: supply an absolute executable path.' >&2
        return 2
    fi
    typeset -g _termsense_zsh_binary=$1
}

termsense_run() {
    if [[ ! -x ${_termsense_zsh_binary:-} || $# == 0 ]]; then
        printf '%s\n' 'TermSense: enable integration and supply an external command.' >&2
        return 2
    fi
    local executable=$1
    shift
    if [[ $executable != */* ]]; then
        executable=$(whence -p -- "$executable") || return 127
    fi
    "$_termsense_zsh_binary" run -- "$executable" "$@"
}

termsense_watch_missing() {
    [[ -x ${_termsense_zsh_binary:-} ]] || return 2
    functions command_not_found_handler >/dev/null 2>&1 && return 0
    function command_not_found_handler {
        printf 'zsh: command not found: %q\n' "$1" >&2
        printf '%s\n' 'TermSense: possible issue: shell.command_not_found (not confirmed).' >&2
        return 127
    }
    typeset -g _termsense_zsh_missing_definition=$(functions command_not_found_handler)
}

termsense_disable() {
    local name
    if (( ${+_termsense_zsh_wrappers} )); then
        for name in "${(@k)_termsense_zsh_wrappers}"; do
            if [[ $(functions "$name") == "${_termsense_zsh_wrappers[$name]}" ]]; then
                unfunction -- "$name"
            fi
        done
    fi
    if [[ -n ${_termsense_zsh_missing_definition:-} &&
        $(functions command_not_found_handler) == "$_termsense_zsh_missing_definition" ]]; then
        unfunction command_not_found_handler
    fi
    unset _termsense_zsh_binary _termsense_zsh_missing_definition _termsense_zsh_wrappers
}

_termsense_zsh_ready() {
    [[ ${TERMSENSE_BYPASS:-0} != 1 && ${TERMSENSE_OUTPUT:-} != quiet &&
       -x ${_termsense_zsh_binary:-} && $ZSH_SUBSHELL == 0 &&
       -t 0 && -t 1 && -t 2 ]]
}

_termsense_zsh_eligible() {
    local name=$1
    shift
    case $name in
        git)
            (( $# <= 18 )) || return 1
            while (( $# )); do
                case $1 in
                    -C|--git-dir|--work-tree)
                        (( $# >= 2 )) || return 1
                        shift 2
                        ;;
                    --git-dir=?*|--work-tree=?*|--no-pager|--no-optional-locks|--no-replace-objects|--literal-pathspecs)
                        shift
                        ;;
                    *) break ;;
                esac
            done
            [[ ( $# == 1 && $1 == status ) ||
               ( $# == 2 && $1 == status && $2 == --short ) ||
               ( $# == 2 && $1 == rev-parse && $2 == HEAD ) ]]
            ;;
        python|python3)
            setopt localoptions extendedglob
            [[ $# == 2 && $1 == -c &&
               $2 == [[:blank:]]#import[[:blank:]]##[a-zA-Z_][a-zA-Z_0-9]#(.[a-zA-Z_][a-zA-Z_0-9]#)#[[:blank:]]# ]]
            ;;
        ls|cat|stat|head|tail)
            if [[ $name == ls && $1 == --color=auto ]]; then
                shift
            fi
            [[ $# == 1 && -n $1 && $1 != -* ]]
            ;;
        *) return 1 ;;
    esac
}

# Rust validates the full shape before capturing stderr. Keep unrelated and
# potentially interactive forms on the direct shell path.
_termsense_zsh_syntax_shape() {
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

_termsense_zsh_command() {
    emulate -L zsh
    local name=$1 executable
    shift
    if _termsense_zsh_ready && _termsense_zsh_eligible "$name" "$@" &&
       executable=$(whence -p -- "$name") && [[ $executable == /* ]]; then
        TERMSENSE_AUTO_DIAGNOSIS=1 "$_termsense_zsh_binary" run -- "$executable" "$@"
    elif [[ $name != cat && $name != stat && $name != head && $name != tail ]] &&
         _termsense_zsh_ready && _termsense_zsh_syntax_shape "$name" "$@" &&
         executable=$(whence -p -- "$name") && [[ $executable == /* ]]; then
        "$_termsense_zsh_binary" run --automatic-syntax -- "$executable" "$@"
    else
        command "$name" "$@"
    fi
}

termsense_auto_start() {
    # Package startup is silent if the binary was removed or is unavailable.
    [[ ${TERMSENSE_BYPASS:-0} != 1 && ${TERMSENSE_OUTPUT:-} != quiet ]] || return 0
    [[ $# == 1 && $1 == /* && -f $1 && -x $1 ]] || return 0
    (( ${+_termsense_zsh_wrappers} )) && return 0
    termsense_enable "$1"
    typeset -gA _termsense_zsh_wrappers=()
    local name
    for name in git python python3 ls cat stat head tail cargo docker systemctl cd command_not_found_handler; do
        if alias "$name" >/dev/null 2>&1 || functions "$name" >/dev/null 2>&1; then
            continue
        fi
        case $name in
            cd)
                function cd {
                    local cd_status
                    if builtin cd "$@"; then return 0; else cd_status=$?; fi
                    if [[ $# == 1 && $1 == /* ]] && _termsense_zsh_ready; then
                        printf '%s\n' 'TermSense: The shell could not enter the directory.' \
                            '  Check the path and whether you can access its parent directories.' >&2
                    fi
                    return "$cd_status"
                }
                ;;
            command_not_found_handler)
                # An existing handler may have side effects or its own status.
                # Only install this handler when Zsh has no handler to preserve.
                function command_not_found_handler {
                    printf 'zsh: command not found: %q\n' "$1" >&2
                    if [[ ${TERMSENSE_BYPASS:-0} != 1 && ${TERMSENSE_OUTPUT:-} != quiet &&
                          -x ${_termsense_zsh_binary:-} && -t 2 ]]; then
                        "$_termsense_zsh_binary" shell-missing -- "$@"
                    fi
                    return 127
                }
                ;;
            *)
                whence -p -- "$name" >/dev/null || continue
                case $name in
                    git) function git { _termsense_zsh_command git "$@"; } ;;
                    python) function python { _termsense_zsh_command python "$@"; } ;;
                    python3) function python3 { _termsense_zsh_command python3 "$@"; } ;;
                    ls) function ls { _termsense_zsh_command ls "$@"; } ;;
                    cat) function cat { _termsense_zsh_command cat "$@"; } ;;
                    stat) function stat { _termsense_zsh_command stat "$@"; } ;;
                    head) function head { _termsense_zsh_command head "$@"; } ;;
                    tail) function tail { _termsense_zsh_command tail "$@"; } ;;
                    cargo) function cargo { _termsense_zsh_command cargo "$@"; } ;;
                    docker) function docker { _termsense_zsh_command docker "$@"; } ;;
                    systemctl) function systemctl { _termsense_zsh_command systemctl "$@"; } ;;
                esac
                ;;
        esac
        _termsense_zsh_wrappers[$name]=$(functions "$name")
    done
    return 0
}
