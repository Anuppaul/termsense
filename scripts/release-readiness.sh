#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
git diff --check
git ls-files --error-unmatch Cargo.lock >/dev/null
test -s LICENSE
test -s CHANGELOG.md
bash scripts/check-local.sh
git diff --exit-code -- Cargo.lock
tmp="$(mktemp -d)"
trap 'rm -rf -- "$tmp"' EXIT
bash scripts/package-deb.sh --skip-build --output "$tmp"
shopt -s nullglob
packages=("$tmp"/*.deb)
[[ ${#packages[@]} -eq 1 ]]
dpkg-deb --extract "${packages[0]}" "$tmp/extracted"
test -x "$tmp/extracted/usr/bin/termsense"
test ! -e "$tmp/extracted/usr/share/termsense/default.conf"
"$tmp/extracted/usr/bin/termsense" status
printf '%s\n' 'E: Unable to locate package fixture' |
  "$tmp/extracted/usr/bin/termsense" diagnose apt --status 100 |
  grep -Fq '"kind":"apt_package_unavailable"'
if "$tmp/extracted/usr/bin/termsense" suggest git >/dev/null 2>&1; then
  printf '%s\n' 'Obsolete CLI accepted by packaged binary' >&2
  exit 1
fi
printf '%s\n' 'Release readiness: PASS'
