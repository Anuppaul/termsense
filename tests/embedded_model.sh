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
printf 'Embedded security and parity checks: PASS\n'
