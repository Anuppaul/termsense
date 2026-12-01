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
bash scripts/install.sh --prefix "$HOME/.local" --bashrc "$rc" --skip-build > "$tmp/install.log"
cmp "$tmp/expected" "$rc"
test -x "$HOME/.local/bin/termsense"
test ! -e "$XDG_CONFIG_HOME/termsense/config.conf"
! grep -E 'live suggestions|commands indexed|accept suggestion' "$tmp/install.log"
printf '%s\n' 'E: Unable to locate package fixture' | "$HOME/.local/bin/termsense" diagnose apt --status 100 | grep -Fq '"kind":"apt_package_unavailable"'
bash scripts/uninstall.sh --prefix "$HOME/.local" --bashrc "$rc"
test ! -e "$HOME/.local/bin/termsense"
cmp "$tmp/expected" "$rc"
printf '%s\n' 'Diagnostic-only installation regression: PASS'
