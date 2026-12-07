# Fish vendor configuration is loaded for both interactive and script shells.
if status is-interactive; and test -x /usr/bin/termsense; and test -r /usr/share/termsense/terminal-integration.fish
    builtin source /usr/share/termsense/terminal-integration.fish
    and termsense_auto_start /usr/bin/termsense
end
