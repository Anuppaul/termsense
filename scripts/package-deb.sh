#!/usr/bin/env bash
set -euo pipefail
umask 022
export LC_ALL=C TZ=UTC

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
output_dir="${TERMSENSE_DIST_DIR:-$repo_root/dist}"
skip_build="${TERMSENSE_SKIP_BUILD:-0}"
arch_override=""
binary="${TERMSENSE_RELEASE_BINARY:-$repo_root/target/release/termsense}"

usage() {
  cat <<'EOF'
Usage: scripts/package-deb.sh [options]

Options:
  --output DIR    Output directory (default: ./dist)
  --arch ARCH     Debian architecture override
  --skip-build    Reuse target/release/termsense
  -h, --help      Show this help
EOF
}

while (($#)); do
  case "$1" in
    --output)
      [[ $# -ge 2 ]] || { printf 'missing value for --output\n' >&2; exit 2; }
      output_dir="$2"
      shift 2
      ;;
    --arch)
      [[ $# -ge 2 ]] || { printf 'missing value for --arch\n' >&2; exit 2; }
      arch_override="$2"
      shift 2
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
  printf 'TermSense packaging requires Linux.\n' >&2
  exit 1
}

command -v dpkg-deb >/dev/null 2>&1 || {
  printf 'dpkg-deb is required to build a Debian package.\n' >&2
  exit 1
}

cd "$repo_root"
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}
[[ "$SOURCE_DATE_EPOCH" =~ ^[0-9]+$ ]] || {
  printf 'Invalid SOURCE_DATE_EPOCH\n' >&2
  exit 2
}
export SOURCE_DATE_EPOCH

if [[ "$skip_build" == "1" ]]; then
  [[ -x "$binary" ]] || {
    printf 'target/release/termsense not found; remove --skip-build or build first.\n' >&2
    exit 1
  }
else
  command -v cargo >/dev/null 2>&1 || {
    printf 'cargo is required to build TermSense.\n' >&2
    exit 1
  }
  cargo build --release --locked
fi

version="$(
  awk '
    /^\[package\]$/ { in_package = 1; next }
    /^\[/ && $0 != "[package]" { in_package = 0 }
    in_package && $1 == "version" {
      gsub(/"/, "", $3)
      print $3
      exit
    }
  ' Cargo.toml
)"

[[ -n "$version" ]] || {
  printf 'could not read package version from Cargo.toml\n' >&2
  exit 1
}

if [[ -n "$arch_override" ]]; then
  deb_arch="$arch_override"
else
  case "$(uname -m)" in
    x86_64) deb_arch="amd64" ;;
    aarch64|arm64) deb_arch="arm64" ;;
    *)
      printf 'unsupported architecture %s; pass --arch explicitly.\n' "$(uname -m)" >&2
      exit 1
      ;;
  esac
fi

stage="$(mktemp -d)"
trap 'rm -rf -- "$stage"' EXIT

mkdir -p "$stage/DEBIAN" "$stage/usr/bin" "$stage/usr/share/doc/termsense" "$stage/usr/share/termsense"
mkdir -p "$stage/etc/profile.d" "$stage/etc/bash_completion.d" "$stage/usr/share/fish/vendor_conf.d"
chmod 0755 "$stage"

install -m 0755 "$binary" "$stage/usr/bin/termsense"
install -m 0644 README.md "$stage/usr/share/doc/termsense/README.md"
install -m 0644 CHANGELOG.md "$stage/usr/share/doc/termsense/CHANGELOG.md"
install -m 0644 LICENSE "$stage/usr/share/doc/termsense/copyright"
install -m 0644 THIRD_PARTY_NOTICES.md "$stage/usr/share/doc/termsense/THIRD_PARTY_NOTICES.md"
python3 scripts/collect-third-party-licenses.py "$stage/usr/share/doc/termsense/third-party-licenses"
for shell in bash zsh fish; do
  install -m 0644 "scripts/terminal-integration.$shell" "$stage/usr/share/termsense/terminal-integration.$shell"
done
install -m 0644 scripts/shell-startup/termsense.bash "$stage/usr/share/termsense/startup.bash"
install -m 0644 scripts/shell-startup/termsense.zsh "$stage/usr/share/termsense/startup.zsh"
install -m 0644 scripts/shell-startup/termsense.fish "$stage/usr/share/fish/vendor_conf.d/termsense.fish"
# dpkg owns both entry points, so removal needs no edits to another package's conffiles.
ln -s /usr/share/termsense/startup.bash "$stage/etc/profile.d/termsense.sh"
ln -s /usr/share/termsense/startup.bash "$stage/etc/bash_completion.d/termsense"
# The integrated-research candidate supersedes the earlier local package.
deb_version=${version/-/\~}-13
glibc=$(readelf --version-info "$binary" | awk '
  { while (match($0, /GLIBC_[0-9]+(\.[0-9]+)+/)) {
    print substr($0,RSTART+6,RLENGTH-6); $0=substr($0,RSTART+RLENGTH)
  } }
' | sort -Vu | tail -n 1)
depends=bash-completion
if [[ -n "$glibc" ]]; then depends="libc6 (>= $glibc), $depends"; fi
installed_bytes=$(find "$stage" \( -type f -o -type l \) -printf '%s\n' | awk '{ total += $1 } END { print total }')

cat > "$stage/DEBIAN/control" <<EOF
Package: termsense
Version: $deb_version
Section: utils
Priority: optional
Architecture: $deb_arch
Maintainer: TermSense Contributors
Depends: $depends
Installed-Size: $(( (installed_bytes + 1023) / 1024 ))
Description: Offline terminal error diagnosis for Linux
 TermSense diagnoses command failures locally and offers manual checks.
 Automatically integrates with supported interactive Bash and Fish sessions.
 Includes a Zsh loader for site configuration. Contextual inspection is opt-in.
Homepage: https://github.com/Anuppaul/termsense
EOF

mkdir -p "$output_dir"
artifact="$output_dir/termsense_${version}_${deb_arch}.deb"
find "$stage" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
dpkg-deb --build --root-owner-group "$stage" "$artifact" >/dev/null

printf 'Debian package created: %s\n' "$artifact"
printf 'Install with: sudo apt install %q\n' "$artifact"
