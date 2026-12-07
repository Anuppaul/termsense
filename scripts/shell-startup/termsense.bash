# Sourced by Debian/Ubuntu's Bash login profile or bash-completion compatibility loader.
# The distro's /etc/bash.bashrc has already initialized command_not_found_handle.
case $- in
  *i*) ;;
  *) return 0 ;;
esac

if [ -n "${BASH_VERSION-}" ] && ! shopt -oq posix &&
   [ -z "${_termsense_package_bash_loaded-}" ] &&
   [ -x /usr/bin/termsense ] && [ -r /usr/share/termsense/terminal-integration.bash ]; then
  _termsense_package_bash_loaded=1
  builtin source /usr/share/termsense/terminal-integration.bash &&
    \termsense_auto_start /usr/bin/termsense || true
fi
