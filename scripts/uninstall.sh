#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
source "$repo_root/scripts/shell-migration.sh"

prefix="${TERMSENSE_PREFIX:-$HOME/.local}"
bashrc="${TERMSENSE_BASHRC:-$HOME/.bashrc}"
purge=0

usage() {
  cat <<'EOF'
Usage: scripts/uninstall.sh [options]

Options:
  --prefix PATH   Installed prefix (default: ~/.local)
  --bashrc PATH   Bash rc file to clean (default: ~/.bashrc)
  --purge         Also remove TermSense cache/state/config directories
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
    --purge)
      purge=1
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

if (( purge )); then
  roots=("${XDG_CACHE_HOME:-$HOME/.cache}" "${XDG_STATE_HOME:-$HOME/.local/state}" "${XDG_CONFIG_HOME:-$HOME/.config}")
  for root in "${roots[@]}"; do
    if [[ "$root" != /* || "$(realpath -m -- "$root")" == / ]]; then
      printf 'Purge requires absolute, non-root cache, state, and config directories.\n' >&2
      exit 2
    fi
    target=$(realpath -m -- "$root/termsense")
    if [[ "$repo_root" == "$target" || "$repo_root" == "$target/"* ]]; then
      printf 'Purge target contains the source checkout.\n' >&2
      exit 2
    fi
  done
fi

share="$prefix/share/termsense"
[[ ! -L "$share" ]] || { printf 'Cannot uninstall shell adapters through a symlink.\n' >&2; exit 1; }
termsense_migrate_bashrc "$bashrc"
binary="$prefix/bin/termsense"
rm -f -- "$binary" "$binary.previous"
for shell in bash zsh fish; do
  rm -f -- "$share/terminal-integration.$shell"
done
rmdir -- "$share" 2>/dev/null || true

if (( purge )); then
  for root in "${roots[@]}"; do
    rm -rf -- "$root/termsense"
  done
fi

printf 'TermSense binary removed: %s\n' "$binary"
printf 'TermSense Bash managed block removed from: %s\n' "$bashrc"
if (( purge )); then
  printf 'TermSense cache/state/config purged.\n'
fi
