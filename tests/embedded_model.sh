#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
# Synthetic zero-weight fixture, never a trained or approved diagnostic model.
python3 - "$work" <<'PY'
import hashlib, json, sys
from pathlib import Path
root = Path(sys.argv[1])
model = b"TSNV2F32" + bytes(540664 - 8)
(root / "fixture.tsmodel").write_bytes(model)
catalog = Path("benchmarks/diagnosis/data/knowledge-draft-v2.json").read_bytes()
(root / "report.json").write_text(json.dumps(dict(
    sha256=hashlib.sha256(model).hexdigest(),
    catalog_sha256=hashlib.sha256(catalog).hexdigest(),
    labels=["__unknown__"] + sorted(e["id"] for e in json.loads(catalog)["entries"]),
    format="TSNV2F32", bytes=len(model), buckets=4096, width=32,
    production_approved=False)))
PY
pin=$(sha256sum "$work/fixture.tsmodel" | cut -d' ' -f1)
bash scripts/build-embedded.sh "$work/fixture.tsmodel" "$work/report.json" "$pin" "$work/dist"
binary="$work/dist/termsense"
printf '%s\n' 'fatal: not a git repository' > "$work/stderr"
"$binary" neural-expanded git --status 128 --model "$work/fixture.tsmodel" --sha256 "$pin" < "$work/stderr" > "$work/external"
"$binary" neural-expanded git --status 128 --embedded --sha256 "$pin" < "$work/stderr" > "$work/embedded"
cmp "$work/external" "$work/embedded"
python3 - "$work/dist/model-identity.json" "$pin" <<'PY'
import json, sys
from pathlib import Path
identity = json.loads(Path(sys.argv[1]).read_text())
assert identity["enabled"] is True
assert identity["model_sha256"] == sys.argv[2]
assert identity["production_approved"] is False
assert identity["automatic_experimental"] is False
assert identity["bytes"] == 540664 and identity["classes"] == 123
PY
rm "$work/fixture.tsmodel"
"$binary" neural-expanded git --status 128 --embedded --sha256 "$pin" < "$work/stderr" > "$work/standalone"
cmp "$work/embedded" "$work/standalone"
if "$binary" neural-expanded git --status 128 --embedded --sha256 "$(printf '%064d' 0)" < "$work/stderr"; then
    echo "Wrong embedded digest accepted" >&2
    exit 1
fi
# Terminal selection remains calibrated, explicitly experimental and fail-closed.
python3 - "$work" "$pin" <<'PY'
import json, sys
from pathlib import Path
root = Path(sys.argv[1])
(root / "calibration.json").write_text(json.dumps(dict(
    schema_version=1, model_sha256=sys.argv[2], dataset_sha256="a"*64,
    production_approved=False, gates={}, centroids={})))
PY
calpin=$(sha256sum "$work/calibration.json" | cut -d' ' -f1)
export TERMSENSE_EXPERIMENTAL=1 TERMSENSE_EXPANDED_EMBEDDED=1
export TERMSENSE_EXPANDED_MODEL_SHA256="$pin"
export TERMSENSE_EXPANDED_CALIBRATION="$work/calibration.json"
export TERMSENSE_EXPANDED_CALIBRATION_SHA256="$calpin"
unset TERMSENSE_EXPANDED_MODEL TERMSENSE_OUTPUT
status=0
"$binary" run -- /bin/sh -c 'printf "Permission denied\n" >&2; exit 42' 2>"$work/terminal" || status=$?
[[ "$status" == 42 ]]
! grep -Fq 'Calibrated V2 experimental inference unavailable' "$work/terminal"
! grep -Fq 'Calibrated V2 experimental candidate:' "$work/terminal"
status=0
TERMSENSE_EXPANDED_MODEL="$work/missing" "$binary" run -- /bin/sh -c 'printf "Permission denied\n" >&2; exit 42' 2>"$work/conflict" || status=$?
[[ "$status" == 42 ]]
grep -Fq 'Calibrated V2 experimental inference unavailable' "$work/conflict"
unset TERMSENSE_EXPERIMENTAL TERMSENSE_EXPANDED_EMBEDDED TERMSENSE_EXPANDED_MODEL_SHA256 TERMSENSE_EXPANDED_CALIBRATION TERMSENSE_EXPANDED_CALIBRATION_SHA256
bash scripts/package-embedded.sh "$work/dist" "$work/package-a"
bash scripts/package-embedded.sh "$work/dist" "$work/package-b"
cmp "$work/package-a/SHA256SUMS" "$work/package-b/SHA256SUMS"
dpkg-deb --extract "$work/package-a/"*.deb "$work/extracted"
cmp "$binary" "$work/extracted/usr/bin/termsense"
cmp "$work/dist/model-identity.json" "$work/extracted/usr/share/termsense/model-identity.json"
tar -xzf "$work/package-a/"*.tar.gz -C "$work"
cmp "$binary" "$work/termsense-embedded/termsense"
bash scripts/embedded-runtime-smoke.sh "$work/extracted/usr/bin/termsense"
# Test signing and verification with an ephemeral test key only.
openssl genpkey -algorithm ED25519 -out "$work/test-private.pem"
openssl pkey -in "$work/test-private.pem" -pubout -out "$work/test-public.pem"
openssl pkeyutl -sign -inkey "$work/test-private.pem" -rawin \
    -in "$work/package-a/SHA256SUMS" -out "$work/test.sig"
bash scripts/verify-embedded-packages.sh "$work/package-a" "$work/test-public.pem" "$work/test.sig"
openssl genpkey -algorithm ED448 -out "$work/wrong-algorithm-private.pem"
openssl pkey -in "$work/wrong-algorithm-private.pem" -pubout -out "$work/wrong-algorithm-public.pem"
openssl pkeyutl -sign -inkey "$work/wrong-algorithm-private.pem" -rawin \
    -in "$work/package-a/SHA256SUMS" -out "$work/wrong-algorithm.sig"
if bash scripts/verify-embedded-packages.sh "$work/package-a" "$work/wrong-algorithm-public.pem" "$work/wrong-algorithm.sig"; then
    echo "Non-Ed25519 signing key accepted" >&2
    exit 1
fi
cp -a "$work/package-a" "$work/tampered-package"
packages=("$work/tampered-package/"*.deb)
[[ ${#packages[@]} -eq 1 && -f "${packages[0]}" ]]
printf 'x' >> "${packages[0]}"
if bash scripts/verify-embedded-packages.sh "$work/tampered-package" "$work/test-public.pem" "$work/test.sig"; then
    echo "Tampered package accepted" >&2
    exit 1
fi
printf '\n' >> "$work/package-b/SHA256SUMS"
if bash scripts/verify-embedded-packages.sh "$work/package-b" "$work/test-public.pem" "$work/test.sig"; then
    echo "Tampered manifest accepted" >&2
    exit 1
fi
mkdir "$work/oversized-manifest"
truncate -s 4097 "$work/oversized-manifest/SHA256SUMS"
if output=$(bash scripts/verify-embedded-packages.sh "$work/oversized-manifest" "$work/test-public.pem" "$work/test.sig" 2>&1); then
    echo "Oversized manifest accepted" >&2
    exit 1
fi
[[ "$output" == 'Oversized manifest' ]]
if [[ -n "${TERMSENSE_TEST_PACKAGE_OUTPUT:-}" ]]; then
    mkdir -- "$TERMSENSE_TEST_PACKAGE_OUTPUT"
    cp "$work/package-a/"*.deb "$TERMSENSE_TEST_PACKAGE_OUTPUT/"
fi
printf 'Embedded security, parity, packaging and signature checks: PASS\n'
