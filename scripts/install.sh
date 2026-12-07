#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
prefix="${TERMSENSE_PREFIX:-$HOME/.local}"
bashrc="${TERMSENSE_BASHRC:-$HOME/.bashrc}"
migrate_shell=1
rollback=0
skip_build="${TERMSENSE_SKIP_BUILD:-0}"

usage() {
  cat <<'EOF'
Usage: scripts/install.sh [options]

Options:
  --prefix PATH   Install under PATH (default: ~/.local)
  --bashrc PATH   Bash rc file to migrate (default: ~/.bashrc)
  --no-shell      Leave Bash rc unchanged
  --rollback      Restore the saved previous binary without building
  --skip-build    Reuse target/release/termsense instead of running Cargo
  -h, --help      Show this help
EOF
}

while (($#)); do
  case "$1" in
    --prefix)
      [[ $# -ge 2 ]] || { printf 'missing value for --prefix\n' >&2; exit 2; }
      prefix="$2"
      shift 2
      ;;
    --bashrc)
      [[ $# -ge 2 ]] || { printf 'missing value for --bashrc\n' >&2; exit 2; }
      bashrc="$2"
      shift 2
      ;;
    --no-shell)
      migrate_shell=0
      shift
      ;;
    --rollback)
      rollback=1
      shift
      ;;
    --skip-build)
      skip_build=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      printf 'unknown option: %s\n' "$1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

[[ "$(uname -s)" == "Linux" ]] || {
  printf 'TermSense is Linux-only.\n' >&2
  exit 1
}

cd "$repo_root"

source "$repo_root/scripts/shell-migration.sh"
bin_dir="$prefix/bin"
binary="$bin_dir/termsense"
previous="$bin_dir/termsense.previous"

replace_binary() (
  local source=$1 destination=$2 pending
  pending=$(mktemp -- "$bin_dir/.termsense-bin.XXXXXXXX") || return 1
  trap 'rm -f -- "$pending"' EXIT
  install -m 0755 -- "$source" "$pending" || return 1
  mv -fT -- "$pending" "$destination"
)

if (( rollback )); then
  [[ -f "$previous" && ! -L "$previous" && -x "$previous" ]] || {
    printf 'No saved previous TermSense binary.\n' >&2
    exit 1
  }
  replace_binary "$previous" "$binary"
  printf 'Restored previous TermSense binary: %s\n' "$binary"
  exit 0
fi

if [[ "$skip_build" == "1" ]]; then
  [[ -x target/release/termsense ]] || {
    printf 'target/release/termsense not found; remove --skip-build or build first.\n' >&2
    exit 1
  }
else
  command -v cargo >/dev/null 2>&1 || {
    printf 'cargo is required to build TermSense from source.\n' >&2
    exit 1
  }
  cargo build --release --locked
fi

share="$prefix/share/termsense"
[[ ! -L "$share" ]] || { printf 'Cannot install shell adapters through a symlink.\n' >&2; exit 1; }
if (( migrate_shell )); then
  termsense_migrate_bashrc "$bashrc"
fi

mkdir -p "$bin_dir" "$share"
for shell in bash zsh fish; do
  pending=$(mktemp -- "$share/.termsense-adapter.XXXXXXXX")
  trap 'rm -f -- "$pending"' EXIT
  install -m 0644 -- "scripts/terminal-integration.$shell" "$pending"
  mv -fT -- "$pending" "$share/terminal-integration.$shell"
  trap - EXIT
done
if [[ -f "$binary" && ! -L "$binary" && -x "$binary" ]] && ! cmp -s "$binary" target/release/termsense; then
  replace_binary "$binary" "$previous"
fi
replace_binary target/release/termsense "$binary"

_termsense_canonical_dir() {
  local dir="${1:-.}"
  (cd -P -- "$dir" 2>/dev/null && pwd -P)
}

_termsense_path_contains() {
  local needle="$1"
  local canonical_needle entry canonical_entry
  local -a path_entries
  canonical_needle="$(_termsense_canonical_dir "$needle")" || return 1
  IFS=: read -r -a path_entries <<< "${PATH:-}"
  for entry in "${path_entries[@]}"; do
    canonical_entry="$(_termsense_canonical_dir "$entry")" || continue
    [[ "$canonical_entry" == "$canonical_needle" ]] && return 0
  done
  return 1
}

bin_dir_on_path=0
if _termsense_path_contains "$bin_dir"; then
  bin_dir_on_path=1
fi

printf '\nTermSense — offline terminal error diagnosis\n'
printf 'Installed binary: %s\n' "$binary"
printf 'Optional shell adapters: %s\n' "$share"
printf 'For this source install, source the matching adapter and run termsense_auto_start %q in interactive shell startup.\n' "$binary"
printf 'Check capabilities: %q status\n' "$binary"
if (( ! bin_dir_on_path )); then
  printf 'Note: %s is not on your PATH.\n' "$bin_dir"
  printf 'To add it for this session: export PATH=%q:$PATH\n' "$bin_dir"
fi
