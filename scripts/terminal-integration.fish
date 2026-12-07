# Selective interactive Fish integration. Source this file instead of evaluating it.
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
    if functions -q _termsense_fish_postexec
        _termsense_fish_postexec
    end
    set -l expected $_termsense_fish_definitions
    for name in $_termsense_fish_wrappers
        set -l actual (functions "$name" | string collect)
        if test "$actual" = "$expected[1]"
            functions --erase "$name"
            if contains -- "$name" ls cd fish_command_not_found
                functions --copy "_termsense_fish_original_$name" "$name"
            end
        end
        set -e expected[1]
    end
    functions --erase _termsense_fish_preexec _termsense_fish_postexec \
        _termsense_fish_original_ls _termsense_fish_original_cd _termsense_fish_original_fish_command_not_found
    set -e _termsense_fish_wrappers _termsense_fish_definitions _termsense_fish_simple_input
    set -e _termsense_fish_binary
    return 0
end

function _termsense_fish_ready
    # A backgrounded Fish function can still have all three TTY descriptors.
    # Check the preexec gate as well as descriptors, without evaluating input.
    set -q _termsense_fish_simple_input; and test "$TERMSENSE_BYPASS" != 1
    and test "$TERMSENSE_OUTPUT" != quiet
    and test -x "$_termsense_fish_binary"
    and not status is-command-substitution
    and test -t 0; and test -t 1; and test -t 2
    and begin
        not set -q argv[1]; or test (status current-command) = "$argv[1]"
    end
end

function _termsense_fish_eligible
    set -l name "$argv[1]"
    set -e argv[1]
    switch "$name"
        case git
            test (count $argv) -le 18; or return 1
            while set -q argv[1]
                switch "$argv[1]"
                    case -C --git-dir --work-tree
                        set -q argv[2]; or return 1
                        set -e argv[1..2]
                    case '--git-dir=?*' '--work-tree=?*' --no-pager --no-optional-locks --no-replace-objects --literal-pathspecs
                        set -e argv[1]
                    case '*'
                        break
                end
            end
            if not set -q argv[2]
                test "$argv[1]" = status
            else if not set -q argv[3]
                test "$argv[1]" = status -a "$argv[2]" = --short
                or test "$argv[1]" = rev-parse -a "$argv[2]" = HEAD
            else
                return 1
            end
        case python python3
            test (count $argv) -eq 2; and test "$argv[1]" = -c
            and string match -qr '^[[:blank:]]*import[[:blank:]]+[a-zA-Z_][a-zA-Z_0-9]*(\.[a-zA-Z_][a-zA-Z_0-9]*)*[[:blank:]]*$' -- "$argv[2]"
        case ls cat stat head tail
            if test "$name" = ls -a "$argv[1]" = --color=auto
                set -e argv[1]
            end
            test (count $argv) -eq 1; and test -n "$argv[1]"
            and not string match -q -- '-*' "$argv[1]"
        case '*'
            return 1
    end
end

function _termsense_fish_syntax_shape
    set -l name "$argv[1]"
    set -e argv[1]
    if test (count $argv) -eq 1
        if string match -qr '^--[a-zA-Z0-9-]{2,64}$' -- "$argv[1]"
            and not contains -- "$argv[1]" --help --version --list
            return 0
        end
        if contains -- "$name" git cargo systemctl
            string match -qr '^[a-z]{2,}$' -- "$argv[1]"
            return $status
        end
    else if test "$name" = git; and test (count $argv) -eq 3; and test "$argv[1]" = -C
        string match -qr '^[a-z]{2,}$' -- "$argv[3]"
        return $status
    else if test "$name" = docker; and test (count $argv) -eq 2; and test "$argv[2]" = ls
        string match -qr '^[a-z]{2,}$' -- "$argv[1]"
        return $status
    end
    return 1
end

function _termsense_fish_command
    set -l name "$argv[1]"
    set -e argv[1]
    if _termsense_fish_ready "$name"; and _termsense_fish_eligible "$name" $argv
        set -l executable (command -s -- "$name")
        if string match -q '/*' -- "$executable"
            set -lx TERMSENSE_AUTO_DIAGNOSIS 1
            command "$_termsense_fish_binary" run -- "$executable" $argv
            return $status
        end
    else if _termsense_fish_ready "$name"
        and contains -- "$name" git python python3 ls cargo docker systemctl
        and _termsense_fish_syntax_shape "$name" $argv
        set -l executable (command -s -- "$name")
        if string match -q '/*' -- "$executable"
            command "$_termsense_fish_binary" run --automatic-syntax -- "$executable" $argv
            return $status
        end
    end
    command "$name" $argv
end

function _termsense_fish_vendor_function
    # Fish 4 can embed its standard functions. Earlier versions load them
    # from the system data directory. Leave all other definitions alone.
    set -l location (functions --details "$argv[1]")
    contains -- "$location" "embedded:functions/$argv[1].fish" "$__fish_data_dir/functions/$argv[1].fish"
end

function _termsense_fish_register
    set -ga _termsense_fish_wrappers "$argv[1]"
    set -ga _termsense_fish_definitions (functions "$argv[1]" | string collect)
end

function termsense_auto_start
    if test "$TERMSENSE_BYPASS" = 1; or test "$TERMSENSE_OUTPUT" = quiet
        return 0
    end
    if test (count $argv) -ne 1; or not string match -q '/*' -- "$argv[1]"
        return 0
    end
    if not test -f "$argv[1]"; or not test -x "$argv[1]"; or set -q _termsense_fish_wrappers
        return 0
    end

    termsense_enable "$argv[1]"
    set -g _termsense_fish_wrappers
    set -g _termsense_fish_definitions
    function _termsense_fish_preexec --on-event fish_preexec
        # A permanent wrapper would turn an external background job into a
        # Fish function that can run synchronously in the shell process group.
        # Only install one temporary wrapper for a direct, standalone command.
        # Inspect the current preexec line without evaluating or storing it.
        if string match -qr '[&|<>;()\n]' -- "$argv[1]"
            return 0
        end
        set -g _termsense_fish_simple_input
        if test "$TERMSENSE_BYPASS" = 1; or test "$TERMSENSE_OUTPUT" = quiet; or not test -x "$_termsense_fish_binary"
            return 0
        end
        set -l name (string match -rg '^[[:blank:]]*(git|python3?|ls|cat|stat|head|tail|cargo|docker|systemctl)(?=$|[[:blank:]])' -- "$argv[1]")
        if not set -q name[1]; or functions -q "$name"; or not command -q -- "$name"
            return 0
        end
        function $name --inherit-variable name --wraps $name
            _termsense_fish_command "$name" $argv
        end
        set -g _termsense_fish_temporary "$name"
        set -g _termsense_fish_temporary_definition (functions "$name" | string collect)
    end
    function _termsense_fish_postexec --on-event fish_postexec
        if set -q _termsense_fish_temporary
            set -l actual (functions "$_termsense_fish_temporary" | string collect)
            if test "$actual" = "$_termsense_fish_temporary_definition"
                functions --erase "$_termsense_fish_temporary"
            end
            set -e _termsense_fish_temporary _termsense_fish_temporary_definition
        end
        set -e _termsense_fish_simple_input
    end

    if _termsense_fish_vendor_function ls; and functions --copy ls _termsense_fish_original_ls
        function ls
            # Fish's system GNU ls function uses color and indicators on the
            # terminal. Keep the original for other binaries and contexts.
            if _termsense_fish_ready ls
                and begin; _termsense_fish_eligible ls $argv; or _termsense_fish_syntax_shape ls $argv; end
                set -l executable (command -s -- ls)
                if contains -- "$executable" /usr/bin/ls /bin/ls
                    and not command -q colorls
                    and test "$TERM_PROGRAM" != Apple_Terminal
                    set -lx TERMSENSE_AUTO_DIAGNOSIS 1
                    set -l auto_syntax
                    if _termsense_fish_syntax_shape ls $argv
                        set auto_syntax --automatic-syntax
                    end
                    if set -q __fish_ls_command
                        if test "$__fish_ls_command" = ls
                            command "$_termsense_fish_binary" run $auto_syntax -- "$executable" $__fish_ls_color_opt $__fish_ls_indicators_opt $argv
                            return $status
                        end
                    else
                        command "$_termsense_fish_binary" run $auto_syntax -- "$executable" --color=auto -F $argv
                        return $status
                    end
                end
            end
            _termsense_fish_original_ls $argv
        end
        _termsense_fish_register ls
    end

    if _termsense_fish_vendor_function cd; and functions --copy cd _termsense_fish_original_cd
        function cd
            # Keep Fish's implementation and directory-history behavior.
            _termsense_fish_original_cd $argv
            set -l rc $status
            if test $rc -ne 0; and test (count $argv) -eq 1
                and string match -q '/*' -- "$argv[1]"; and _termsense_fish_ready cd
                printf '%s\n' 'TermSense: The shell could not enter the directory.' \
                    '  Check the path and whether you can access its parent directories.' >&2
            end
            return $rc
        end
        _termsense_fish_register cd
    end

    # Fish before 3.2 emitted an event instead of invoking a direct handler.
    # Do not replace the legacy event or a user-defined fallback handler.
    set -l parts (string split . -- "$version")
    if begin; test "$parts[1]" -ge 4; or test "$parts[1]" -eq 3 -a "$parts[2]" -ge 2; end
        and not functions -q __fish_command_not_found_handler
        and _termsense_fish_vendor_function fish_command_not_found
        and functions --copy fish_command_not_found _termsense_fish_original_fish_command_not_found
        function fish_command_not_found
            # Preserve the distribution handler's output and status.
            if set -q _termsense_fish_in_missing_handler
                return 127
            end
            set -g _termsense_fish_in_missing_handler
            _termsense_fish_original_fish_command_not_found $argv
            set -l rc $status
            set -e _termsense_fish_in_missing_handler
            # Fish uses internal input/output descriptors for this handler.
            # For standalone input, restore terminal I/O for the diagnostic.
            if set -q _termsense_fish_simple_input; and test "$TERMSENSE_BYPASS" != 1
                and test "$TERMSENSE_OUTPUT" != quiet; and test -x "$_termsense_fish_binary"; and test -t 2
                command "$_termsense_fish_binary" shell-missing -- $argv </dev/tty >&2
            end
            return $rc
        end
        _termsense_fish_register fish_command_not_found
    end
    return 0
end
