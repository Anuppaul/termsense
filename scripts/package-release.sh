#!/usr/bin/env bash
set -euo pipefail
umask 022
export LC_ALL=C TZ=UTC
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -C "$repo" log -1 --format=%ct)}
export SOURCE_DATE_EPOCH
output=${1:?Supply a new output directory}
binary=${TERMSENSE_RELEASE_BINARY:-$repo/target/release/termsense}
[[ -x "$binary" ]]
version=$("$binary" --version)
version=${version#termsense }
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[[:alnum:].-]+)?$ ]]
expected=$(awk '/^\[package\]$/{p=1;next} /^\[/{p=0} p && $1=="version"{gsub(/"/,"",$3);print $3;exit}' "$repo/Cargo.toml")
[[ "$version" == "$expected" ]] || { printf 'Binary version and Cargo version differ.\n' >&2; exit 1; }
case "$(uname -m)" in
  x86_64) arch=amd64 ;;
  aarch64) arch=arm64 ;;
  *) exit 2 ;;
esac
mkdir -- "$output"
output=$(cd -- "$output" && pwd)
TERMSENSE_RELEASE_BINARY="$binary" bash "$repo/scripts/package-deb.sh" --skip-build --output "$output"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
name="termsense-${version}-linux-${arch}"
mkdir -p "$stage/$name/shell"
install -m 0755 "$binary" "$stage/$name/termsense"
for file in README.md CHANGELOG.md LICENSE THIRD_PARTY_NOTICES.md; do
  install -m 0644 "$repo/$file" "$stage/$name/$file"
done
python3 "$repo/scripts/collect-third-party-licenses.py" "$stage/$name/third-party-licenses"
for shell in bash zsh fish; do
  install -m 0644 "$repo/scripts/terminal-integration.$shell" "$stage/$name/shell/"
done
tar -C "$stage" --sort=name --mtime="@$SOURCE_DATE_EPOCH" \
  --owner=0 --group=0 --numeric-owner -cf - "$name" |
  gzip -n > "$output/termsense_${version}_linux_${arch}.tar.gz"
(cd "$output" && sha256sum ./*.deb ./*.tar.gz > SHA256SUMS)
