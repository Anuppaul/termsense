#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
git diff --check
git ls-files --error-unmatch Cargo.lock >/dev/null
test -s LICENSE
test -s THIRD_PARTY_NOTICES.md
test -s CHANGELOG.md
lock_before=$(sha256sum Cargo.lock)
bash scripts/check-local.sh
[[ $(sha256sum Cargo.lock) == "$lock_before" ]]
tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
bash scripts/package-release.sh "$tmp/dist"
(cd "$tmp/dist" && sha256sum -c SHA256SUMS)
(umask 077; bash scripts/package-release.sh "$tmp/reproduced")
diff -r "$tmp/dist" "$tmp/reproduced"
shopt -s nullglob
packages=("$tmp/dist"/*.deb)
[[ ${#packages[@]} -eq 1 ]]
dpkg-deb --extract "${packages[0]}" "$tmp/extracted"
test -x "$tmp/extracted/usr/bin/termsense"
test ! -e "$tmp/extracted/usr/share/termsense/default.conf"
for shell in bash zsh fish; do
  cmp "scripts/terminal-integration.$shell" "$tmp/extracted/usr/share/termsense/terminal-integration.$shell"
done
tar -xzf "$tmp/dist/"*.tar.gz -C "$tmp"
cmp "$tmp/extracted/usr/bin/termsense" "$tmp"/termsense-*/termsense
cmp THIRD_PARTY_NOTICES.md "$tmp/extracted/usr/share/doc/termsense/THIRD_PARTY_NOTICES.md"
cmp THIRD_PARTY_NOTICES.md "$tmp"/termsense-*/THIRD_PARTY_NOTICES.md
test -s "$tmp/extracted/usr/share/doc/termsense/third-party-licenses/inventory.json"
diff -r "$tmp/extracted/usr/share/doc/termsense/third-party-licenses" "$tmp"/termsense-*/third-party-licenses
"$tmp/extracted/usr/bin/termsense" status
printf '%s\n' 'E: Unable to locate package fixture' |
  "$tmp/extracted/usr/bin/termsense" diagnose apt --status 100 |
  grep -Fq '"kind":"apt_package_unavailable"'
if "$tmp/extracted/usr/bin/termsense" suggest git >/dev/null 2>&1; then
  printf '%s\n' 'Obsolete CLI accepted by packaged binary' >&2
  exit 1
fi
printf '%s\n' 'Release readiness: PASS'
