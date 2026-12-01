#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
prefix="${TERMSENSE_PREFIX:-$HOME/.local}"
bashrc="${TERMSENSE_BASHRC:-$HOME/.bashrc}"
migrate_shell=1
skip_build="${TERMSENSE_SKIP_BUILD:-0}"

usage() {
  cat <<'EOF'
Usage: scripts/install.sh [options]

Options:
  --prefix PATH   Install under PATH (default: ~/.local)
  --bashrc PATH   Bash rc file to migrate (default: ~/.bashrc)
  --no-shell      Install binary only; leave Bash rc unchanged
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

bin_dir="$prefix/bin"
binary="$bin_dir/termsense"
mkdir -p "$bin_dir"
install -m 0755 target/release/termsense "$binary"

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

# Remove only complete, explicitly managed legacy blocks.
# Never create a new shell hook until diagnostic capture is implemented.
if (( migrate_shell )) && [[ -e "$bashrc" || -L "$bashrc" ]]; then
  if [[ ! -f "$bashrc" || -L "$bashrc" ]]; then
    printf 'Cannot safely migrate non-regular or symlink Bash rc: %s\n' "$bashrc" >&2
    exit 1
  fi

  temp="$(mktemp -- "$(dirname -- "$bashrc")/.termsense-rc.XXXXXXXX")"
  trap 'rm -f -- "$temp"' EXIT
  if ! awk '
    /^# >>> termsense >>>$/ {
      if (managed) { invalid = 1; exit 2 }
      managed = 1; next
    }
    /^# <<< termsense <<<$/ {
      if (!managed) { invalid = 1; exit 2 }
      managed = 0; next
    }
    !managed { print }
    END { if (managed || invalid) exit 2 }
  ' "$bashrc" > "$temp"; then
    printf 'Malformed TermSense markers; Bash rc left unchanged: %s\n' "$bashrc" >&2
    exit 1
  fi
  if ! cmp -s "$bashrc" "$temp"; then
    if grep -Fxq '# >>> termsense >>>' "$bashrc"; then
      chmod --reference="$bashrc" "$temp"
      mv -f -- "$temp" "$bashrc"
      printf 'Legacy TermSense Bash integration removed. Open a new shell.\n'
    fi
  fi
  rm -f -- "$temp"
  trap - EXIT
fi

printf '\nTermSense — offline terminal error diagnosis\n'
printf 'Installed binary: %s\n' "$binary"
printf 'Automatic error capture is not available in this development build.\n'
printf 'Check capabilities: %q status\n' "$binary"
if (( ! bin_dir_on_path )); then
  printf 'Note: %s is not on your PATH.\n' "$bin_dir"
  printf 'To add it for this session: export PATH=%q:$PATH\n' "$bin_dir"
fi
