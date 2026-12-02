# Opt-in interactive Zsh adapter.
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
    if [[ -n ${_termsense_zsh_missing_definition:-} &&
        $(functions command_not_found_handler) == "$_termsense_zsh_missing_definition" ]]; then
        unfunction command_not_found_handler
    fi
    unset _termsense_zsh_binary _termsense_zsh_missing_definition
}
