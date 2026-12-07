#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
cargo fmt --check
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
cargo build --release --locked
for script in scripts/*.sh tests/*.sh; do
  bash -n "$script"
done
bash -n scripts/terminal-integration.bash
bash tests/terminal_integration.sh
bash tests/automatic_bash.sh
bash tests/native_shell_integration.sh
bash tests/automatic_zsh_fish.sh
bash tests/diagnostic_install.sh
printf '%s\n' 'TermSense local checks: PASS'
