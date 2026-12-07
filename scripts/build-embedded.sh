#!/usr/bin/env bash
# Explicit development build; never install or promote a model.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
model=${1:?Supply absolute model path}
report=${2:?Supply training report path}
pin=${3:?Supply independently trusted model SHA-256}
output=${4:?Supply new output directory}
[[ "$model" = /* && "$pin" =~ ^[[:xdigit:]]{64}$ ]]
[[ ! -e "$output" && ! -L "$output" ]]
catalog=$(python3 - "$report" "$pin" <<'PY'
import hashlib, json, sys
from pathlib import Path
with open(sys.argv[1], "rb") as stream:
    raw = stream.read(1024 * 1024 + 1)
if len(raw) > 1024 * 1024:
    raise SystemExit("Oversized training report")
report = json.loads(raw)
catalog = Path("benchmarks/diagnosis/data/knowledge-draft-v2.json").read_bytes()
labels = ["__unknown__"] + sorted(e["id"] for e in json.loads(catalog)["entries"])
digest = hashlib.sha256(catalog).hexdigest()
if (report.get("sha256") != sys.argv[2].lower()
        or report.get("catalog_sha256") != digest
        or report.get("labels") != labels
        or report.get("format") != "TSNV2F32"
        or report.get("bytes") != 540664
        or report.get("buckets") != 4096
        or report.get("width") != 32
        or report.get("production_approved") is not False):
    raise SystemExit("Training report does not match model/catalog contract")
print(digest)
PY
)
export TERMSENSE_EMBEDDED_MODEL="$model"
export TERMSENSE_EMBEDDED_SHA256="$pin"
export TERMSENSE_EMBEDDED_CATALOG_SHA256="$catalog"
export CARGO_TARGET_DIR="$PWD/target/embedded"
cargo build --release --locked --features embedded-model
cargo clippy --locked --features embedded-model --all-targets -- -D warnings
cargo test --locked --features embedded-model
mkdir -- "$output"
install -m 0755 "$CARGO_TARGET_DIR/release/termsense" "$output/termsense"
"$output/termsense" embedded-model-identity > "$output/model-identity.json"
(cd "$output" && sha256sum termsense model-identity.json > SHA256SUMS && sha256sum -c SHA256SUMS)
printf 'Experimental embedded build: %s\n' "$output"
