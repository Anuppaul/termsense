# Opt-in interactive Fish adapter.
status is-interactive; or return 0

function termsense_enable
    if test (count $argv) -ne 1; or not string match -q '/*' -- "$argv[1]"; or not test -f "$argv[1]"; or not test -x "$argv[1]"
        printf '%s\n' 'TermSense: supply an absolute executable path.' >&2
        return 2
    end
    set -g _termsense_fish_binary "$argv[1]"
end

function termsense_run
    if not set -q _termsense_fish_binary; or not test -x "$_termsense_fish_binary"; or test (count $argv) -eq 0
        printf '%s\n' 'TermSense: enable integration and supply an external command.' >&2
        return 2
    end
    set -l executable "$argv[1]"
    if not string match -q '*/*' -- "$executable"
        set executable (command -s -- "$executable"); or return 127
    end
    command "$_termsense_fish_binary" run -- "$executable" $argv[2..-1]
end

function termsense_disable
    set -e _termsense_fish_binary
    return 0
end
