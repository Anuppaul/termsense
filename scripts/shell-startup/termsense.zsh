# For an administrator's guarded include from the global interactive zshrc.
if [[ -o interactive && -z ${_termsense_package_zsh_loaded-} &&
      -x /usr/bin/termsense && -r /usr/share/termsense/terminal-integration.zsh ]]; then
  _termsense_package_zsh_loaded=1
  builtin source /usr/share/termsense/terminal-integration.zsh &&
    \termsense_auto_start /usr/bin/termsense || true
fi
