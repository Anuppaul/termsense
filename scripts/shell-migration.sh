# Source from the installer and uninstaller.
termsense_migrate_bashrc() (
  local bashrc=$1 temp
  [[ -e "$bashrc" || -L "$bashrc" ]] || return 0
  if [[ ! -f "$bashrc" || -L "$bashrc" ]]; then
    printf 'Cannot safely migrate non-regular or symlink Bash rc: %s\n' "$bashrc" >&2
    return 1
  fi
  temp=$(mktemp -- "$(dirname -- "$bashrc")/.termsense-rc.XXXXXXXX") || return 1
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
    return 1
  fi
  if grep -Fxq '# >>> termsense >>>' "$bashrc"; then
    chmod --reference="$bashrc" "$temp" || return 1
    mv -fT -- "$temp" "$bashrc" || return 1
  fi
)
