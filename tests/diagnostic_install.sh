#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
cargo build --release --locked
tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
export HOME="$tmp/home"
export XDG_CONFIG_HOME="$HOME/.config"
export XDG_CACHE_HOME="$HOME/.cache"
export XDG_STATE_HOME="$HOME/.local/state"
mkdir -p "$HOME"
rc="$HOME/.bashrc"
printf '%s\n' '# preserve before' '# >>> termsense >>>' 'eval "$(termsense init bash)"' '# <<< termsense <<<' '# preserve after' > "$rc"
printf '%s\n' '# preserve before' '# preserve after' > "$tmp/expected"
mkdir -p "$HOME/.local/bin"
printf '%s\n' '#!/bin/sh' 'printf "previous binary\n"' > "$HOME/.local/bin/termsense"
chmod 755 "$HOME/.local/bin/termsense"
bash scripts/install.sh --prefix "$HOME/.local" --bashrc "$rc" --skip-build > "$tmp/install.log"
cmp "$tmp/expected" "$rc"
test -x "$HOME/.local/bin/termsense"
for shell in bash zsh fish; do
  cmp "scripts/terminal-integration.$shell" "$HOME/.local/share/termsense/terminal-integration.$shell"
done
test ! -e "$XDG_CONFIG_HOME/termsense/config.conf"
! grep -E 'live suggestions|commands indexed|accept suggestion' "$tmp/install.log"
printf '%s\n' 'E: Unable to locate package fixture' | "$HOME/.local/bin/termsense" diagnose apt --status 100 | grep -Fq '"kind":"apt_package_unavailable"'
bash scripts/install.sh --prefix "$HOME/.local" --rollback
test "$("$HOME/.local/bin/termsense")" = 'previous binary'
bash scripts/install.sh --prefix "$HOME/.local" --bashrc "$rc" --skip-build >/dev/null
printf '%s\n' '# >>> termsense >>>' '# user text' >> "$rc"
cp "$rc" "$tmp/malformed"
if bash scripts/uninstall.sh --prefix "$HOME/.local" --bashrc "$rc"; then
  printf 'Uninstaller accepted a malformed managed block\n' >&2
  exit 1
fi
cmp "$tmp/malformed" "$rc"
test -x "$HOME/.local/bin/termsense"
cp "$tmp/expected" "$rc"
if XDG_CONFIG_HOME=relative bash scripts/uninstall.sh --prefix "$HOME/.local" --bashrc "$rc" --purge; then
  printf 'Uninstaller accepted a relative purge root\n' >&2
  exit 1
fi
test -x "$HOME/.local/bin/termsense"
for directory in "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$XDG_CONFIG_HOME"; do
  mkdir -p "$directory/termsense"
  touch "$directory/termsense/fixture"
done
bash scripts/uninstall.sh --prefix "$HOME/.local" --bashrc "$rc"
test ! -e "$HOME/.local/bin/termsense"
test ! -e "$HOME/.local/bin/termsense.previous"
for shell in bash zsh fish; do
  test ! -e "$HOME/.local/share/termsense/terminal-integration.$shell"
done
cmp "$tmp/expected" "$rc"
for directory in "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$XDG_CONFIG_HOME"; do
  test -f "$directory/termsense/fixture"
done
bash scripts/uninstall.sh --prefix "$HOME/.local" --bashrc "$rc" --purge
for directory in "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$XDG_CONFIG_HOME"; do
  test ! -e "$directory/termsense"
done
printf '%s\n' 'Diagnostic-only installation regression: PASS'
