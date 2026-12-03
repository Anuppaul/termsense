#!/usr/bin/env bash
# Package only an explicit, checksum-verified experimental embedded build.
set -euo pipefail
repo=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
input=$(cd -- "${1:?Supply embedded build directory}" && pwd)
output=${2:?Supply new package output directory}
epoch=${SOURCE_DATE_EPOCH:-$(git -C "$repo" log -1 --format=%ct)}
[[ "$epoch" =~ ^[0-9]+$ ]]
export SOURCE_DATE_EPOCH="$epoch"
export LC_ALL=C TZ=UTC
umask 022
[[ ! -e "$output" && ! -L "$output" ]]
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
install -m 0755 "$input/termsense" "$work/termsense"
install -m 0644 "$input/model-identity.json" "$work/model-identity.json"
(cd "$work" && sha256sum termsense model-identity.json > SHA256SUMS)
cmp "$input/SHA256SUMS" "$work/SHA256SUMS"
"$work/termsense" embedded-model-identity > "$work/actual.json"
cmp "$work/model-identity.json" "$work/actual.json"
pin=$(python3 - "$work/actual.json" <<'PY'
import json, re, sys
with open(sys.argv[1]) as f:
    m = json.load(f)
if (m.get("enabled") is not True or m.get("production_approved") is not False
        or m.get("automatic_experimental") is not False
        or not re.fullmatch(r"[0-9a-f]{64}", m.get("model_sha256") or "")):
    raise SystemExit("Not an experimental embedded executable")
print(m["model_sha256"])
PY
)
version=$("$work/termsense" --version)
version=${version#termsense }
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[[:alnum:].-]+)?$ ]]
expected=$(awk '/^\[package\]$/{p=1;next} /^\[/{p=0} p && $1=="version"{gsub(/"/,"",$3);print $3;exit}' "$repo/Cargo.toml")
[[ "$version" == "$expected" ]]
case "$(uname -m)" in
    x86_64) arch=amd64 ;;
    aarch64) arch=arm64 ;;
    *) exit 2 ;;
esac
stage="$work/deb"
mkdir -p "$stage/DEBIAN" "$stage/usr/bin" "$stage/usr/share/termsense" "$stage/usr/share/doc/termsense-embedded"
install -m 0755 "$work/termsense" "$stage/usr/bin/termsense"
install -m 0644 "$work/model-identity.json" "$stage/usr/share/termsense/model-identity.json"
for shell in bash zsh fish; do
    install -m 0644 "$repo/scripts/terminal-integration.$shell" "$stage/usr/share/termsense/"
done
install -m 0644 "$repo/LICENSE" "$stage/usr/share/doc/termsense-embedded/copyright"
install -m 0644 "$repo/README.md" "$repo/CHANGELOG.md" "$stage/usr/share/doc/termsense-embedded/"
deb_version=${version/-/\~}
glibc=$(readelf --version-info "$work/termsense" | awk '{while(match($0,/GLIBC_[0-9]+(\.[0-9]+)+/)){print substr($0,RSTART+6,RLENGTH-6);$0=substr($0,RSTART+RLENGTH)}}' | sort -Vu | tail -n1)
bytes=$(du --apparent-size -sb "$stage" | cut -f1)
(( bytes < 100000000 ))
cat > "$stage/DEBIAN/control" <<EOF
Package: termsense-embedded
Version: $deb_version
Architecture: $arch
Section: utils
Priority: optional
Maintainer: TermSense Contributors
Conflicts: termsense
Description: Experimental offline TermSense embedded model
 Explicit opt-in inference; not independently validated or production approved.
EOF
if [[ -n "$glibc" ]]; then printf 'Depends: libc6 (>= %s)\n' "$glibc" >> "$stage/DEBIAN/control"; fi
printf 'Installed-Size: %s\n' "$(( (bytes + 1023) / 1024 ))" >> "$stage/DEBIAN/control"
mkdir -- "$output"
output=$(cd -- "$output" && pwd)
name="termsense-embedded_${version}_${arch}"
find "$stage" -exec touch -h -d "@$epoch" {} +
dpkg-deb --build --root-owner-group "$stage" "$output/$name.deb" >/dev/null
portable="$work/portable/termsense-embedded"
mkdir -p "$portable/shell"
install -m 0755 "$work/termsense" "$portable/termsense"
install -m 0644 "$work/model-identity.json" "$portable/model-identity.json"
install -m 0644 "$repo/README.md" "$repo/CHANGELOG.md" "$repo/LICENSE" "$portable/"
for shell in bash zsh fish; do
    install -m 0644 "$repo/scripts/terminal-integration.$shell" "$portable/shell/"
done
tar --sort=name --mtime="@$epoch" --owner=0 --group=0 --numeric-owner -C "$work/portable" -cf - termsense-embedded | gzip -n > "$output/$name.tar.gz"
(cd "$output" && sha256sum "$name.deb" "$name.tar.gz" > SHA256SUMS && sha256sum -c SHA256SUMS)
printf 'Experimental packages, installed payload %s bytes, model %s\n' "$bytes" "$pin"
