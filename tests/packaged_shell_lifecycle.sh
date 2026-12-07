#!/usr/bin/env bash
# Run as root inside a disposable Debian/Ubuntu environment with Bash completion,
# Zsh, Fish, command-not-found, util-linux, and the local package files.
set -euo pipefail

package=${1:?Supply an absolute TermSense .deb path}
previous=${2:-}
[[ $EUID == 0 && $package = /* && -f $package ]]
test_user=termsense-check
useradd -m -s /bin/bash "$test_user"
test_home=/home/$test_user
fixture=$(mktemp -d)
trap 'rm -rf -- "$fixture"' EXIT

apt_install() {
  DEBIAN_FRONTEND=noninteractive apt-get -y --no-install-recommends install "$1"
}

run_pty() {
  runuser -u "$test_user" -- env -i HOME="$test_home" USER="$test_user" \
    LOGNAME="$test_user" TERM=dumb PATH=/usr/bin:/bin SHELL=/bin/sh LC_ALL=C NO_COLOR=1 TERMSENSE_RESEARCH_OFFLINE=1 \
    script -qec "$1" /dev/null <"${2:-/dev/null}" | tr -d '\r'
}

probe_bash='declare -F termsense_auto_start >/dev/null && echo activated || echo inactive'
probe_zsh='(( $+functions[termsense_auto_start] )) && echo activated || echo inactive'
probe_fish='functions -q termsense_auto_start; and echo activated; or echo inactive'
probe_missing='ccd; printf "exit=%s\n" "$?"'

run_acceptance() {
  [[ -n ${TERMSENSE_PTY_ACCEPTANCE:-} ]] || return 0
  local -a flags=("$@")
  if grep -qx 'ID=ubuntu' /etc/os-release; then flags+=(--ubuntu); fi
  runuser -u "$test_user" -- env -i HOME="$test_home" USER="$test_user" \
    LOGNAME="$test_user" PATH=/usr/bin:/bin \
    python3 "$TERMSENSE_PTY_ACCEPTANCE" bash zsh fish "${flags[@]}"
  if [[ $# == 0 && -n ${TERMSENSE_DYNAMIC_PTY_ACCEPTANCE:-} ]]; then
    runuser -u "$test_user" -- env -i HOME="$test_home" USER="$test_user" \
      LOGNAME="$test_user" PATH=/usr/bin:/bin PYTHONDONTWRITEBYTECODE=1 \
      python3 "$TERMSENSE_DYNAMIC_PTY_ACCEPTANCE" bash zsh fish
  fi
  if [[ $# == 0 && -n ${TERMSENSE_REPAIR_PTY_ACCEPTANCE:-} ]]; then
    runuser -u "$test_user" -- env -i HOME="$test_home" USER="$test_user" \
      LOGNAME="$test_user" PATH=/usr/bin:/bin PYTHONDONTWRITEBYTECODE=1 \
      python3 "$TERMSENSE_REPAIR_PTY_ACCEPTANCE" bash zsh fish
  fi
  if [[ $# == 0 && -n ${TERMSENSE_ACTIVE_PTY_ACCEPTANCE:-} ]]; then
    runuser -u "$test_user" -- env -i HOME="$test_home" USER="$test_user" \
      LOGNAME="$test_user" PATH=/usr/bin:/bin PYTHONDONTWRITEBYTECODE=1 \
      python3 "$TERMSENSE_ACTIVE_PTY_ACCEPTANCE" bash zsh fish
  fi
}

check_startup() {
  local expected=$1 zsh_expected=$2
  # Both Bash routes must run without sourcing or editing any test user's rc.
  [[ $(run_pty "/bin/bash -ic '$probe_bash'") == "$expected" ]]
  [[ $(run_pty "/bin/bash -lic '$probe_bash'") == "$expected" ]]
  [[ $(run_pty "BASH_COMPLETION_COMPAT_DIR=/nonexistent /bin/bash -lic '$probe_bash'") == "$expected" ]]
  [[ $(run_pty "/usr/bin/zsh -ic '$probe_zsh'") == "$zsh_expected" ]]
  [[ $(run_pty "/usr/bin/fish -ic '$probe_fish'") == "$expected" ]]
}

check_noninteractive() {
  [[ $(run_pty "/bin/bash -lc '$probe_bash'") == inactive ]]
  [[ $(run_pty "/usr/bin/zsh -lc '$probe_zsh'") == inactive ]]
  [[ $(run_pty "/usr/bin/fish -lc '$probe_fish'") == inactive ]]
}

check_native_handler() {
  local options=$1 baseline=$2 observed native_output
  observed=$(run_pty "/bin/bash $options '$probe_missing'")
  native_output=${observed%%$'\n'TermSense*}
  # Ubuntu can order suggestions that have equal scores differently per invocation.
  if [[ $(sort <<< "$native_output") != "$(sort <<< "${baseline%$'\n'*}")" ]] ||
     [[ ${observed##*$'\n'} != "${baseline##*$'\n'}" || $(grep -c 'TermSense' <<< "$observed") != 1 ]]; then
    printf 'Bash %s command-not-found output or exit status changed unexpectedly.\nBefore:\n%s\nAfter:\n%s\n' \
      "$options" "$baseline" "$observed" >&2
    return 1
  fi
  printf 'Bash %s preserved %s native command-not-found lines and %s with one TermSense explanation\n' \
    "$options" "$(wc -l <<< "$native_output")" "${baseline##*$'\n'}"
}

startup_files=(
  /etc/profile.d/termsense.sh
  /etc/bash_completion.d/termsense
  /usr/share/fish/vendor_conf.d/termsense.fish
  /usr/share/termsense/startup.bash
  /usr/share/termsense/startup.zsh
)

cmp /etc/skel/.bashrc "$test_home/.bashrc"
cp /etc/bash.bashrc "$fixture/system.bashrc"
cp /etc/zsh/zshrc "$fixture/system.zshrc"
cp "$test_home/.bashrc" "$fixture/user.bashrc"
cp "$test_home/.profile" "$fixture/user.profile"
# A user's first Zsh launch otherwise opens the distro's setup wizard.
install -m 0644 -o "$test_user" -g "$test_user" /dev/null "$test_home/.zshrc"
cp "$test_home/.zshrc" "$fixture/user.zshrc"
# The stock Fish REPL may create its own configuration on first startup.
# Establish the native state before installing a TermSense package.
printf 'exit\n' > "$fixture/fish-exit"
run_pty '/usr/bin/fish' "$fixture/fish-exit" >/dev/null
if [[ -f $test_home/.config/fish/config.fish ]]; then
  cp "$test_home/.config/fish/config.fish" "$fixture/user.fish"
fi
check_startup inactive inactive
native_nonlogin=$(run_pty "/bin/bash -ic '$probe_missing'")
native_login=$(run_pty "/bin/bash -lic '$probe_missing'")
[[ $native_nonlogin = *'ccd'* && $native_login = *'ccd'* ]]

apt_install "$package"
for file in "${startup_files[@]}"; do
  if [[ ! -f $file ]]; then
    printf 'Missing package startup file %s\n' "$file" >&2
    exit 1
  fi
  [[ $(dpkg-query --search "$file") == "termsense: $file" ]]
done
cmp "$fixture/system.bashrc" /etc/bash.bashrc
cmp "$fixture/system.zshrc" /etc/zsh/zshrc
# Stock Zsh uses a single global rc file, with no vendor drop-in directory.
check_startup activated inactive
check_noninteractive
check_native_handler -ic "$native_nonlogin"
check_native_handler -lic "$native_login"

printf '\n%s\n' '[[ -r /usr/share/termsense/startup.zsh ]] && source /usr/share/termsense/startup.zsh' >> /etc/zsh/zshrc
cp /etc/zsh/zshrc "$fixture/admin.zshrc"
check_startup activated activated
check_noninteractive
run_acceptance

DEBIAN_FRONTEND=noninteractive apt-get -y --reinstall install "$package"
check_startup activated activated

# Seed user-owned data that package lifecycle operations must preserve.
install -d -o "$test_user" -g "$test_user" "$test_home/.local/state/termsense"
printf '%s\n' keep > "$test_home/.local/state/termsense/fixture"
DEBIAN_FRONTEND=noninteractive apt-get -y remove termsense
check_startup inactive inactive
[[ $(run_pty "/bin/bash -ic '$probe_missing'" | sort) == "$(sort <<< "$native_nonlogin")" ]]
[[ $(run_pty "/bin/bash -lic '$probe_missing'" | sort) == "$(sort <<< "$native_login")" ]]
for file in "${startup_files[@]}"; do
  [[ ! -e $file && ! -L $file ]]
done

if [[ -n $previous ]]; then
  [[ $previous = /* && -f $previous ]]
  dpkg --compare-versions "$(dpkg-deb -f "$previous" Version)" lt "$(dpkg-deb -f "$package" Version)"
  apt_install "$previous"
  # The preceding candidate already activates the supported interactive shells.
  check_startup activated activated
  [[ $(dpkg-query -W -f='${Version}' termsense) == "$(dpkg-deb -f "$previous" Version)" ]]
  apt_install "$package"
  [[ $(dpkg-query -W -f='${Version}' termsense) == "$(dpkg-deb -f "$package" Version)" ]]
  check_startup activated activated
  run_acceptance
else
  apt_install "$package"
  check_startup activated activated
fi

DEBIAN_FRONTEND=noninteractive apt-get -y purge termsense
dpkg --purge termsense
check_startup inactive inactive
run_acceptance --purged
[[ $(run_pty "/bin/bash -ic '$probe_missing'" | sort) == "$(sort <<< "$native_nonlogin")" ]]
[[ $(run_pty "/bin/bash -lic '$probe_missing'" | sort) == "$(sort <<< "$native_login")" ]]
for file in "${startup_files[@]}"; do
  [[ ! -e $file && ! -L $file ]]
done
[[ ! -e /usr/bin/termsense ]]
if [[ -f $fixture/user.fish ]]; then
  cmp "$fixture/user.fish" "$test_home/.config/fish/config.fish"
else
  [[ ! -e $test_home/.config/fish/config.fish ]]
fi
cmp "$fixture/system.bashrc" /etc/bash.bashrc
cmp "$fixture/admin.zshrc" /etc/zsh/zshrc
cmp "$fixture/user.bashrc" "$test_home/.bashrc"
cmp "$fixture/user.profile" "$test_home/.profile"
cmp "$fixture/user.zshrc" "$test_home/.zshrc"
[[ $(cat "$test_home/.local/state/termsense/fixture") == keep ]]
printf '%s\n' 'Packaged shell lifecycle: PASS'
