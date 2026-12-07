#!/usr/bin/env bash
# Compare independent clean Cargo target directories, with identical source,
# toolchain, model and explicit normalized build paths. No installation.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."
model=${1:?Absolute model path required}
pin=${2:?Trusted model digest required}
output=${3:?New report directory required}
[[ "$model" = /* && "$pin" =~ ^[[:xdigit:]]{64}$ ]]
[[ ! -e "$output" && ! -L "$output" ]]
repo=$PWD
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
export LC_ALL=C TZ=UTC CARGO_INCREMENTAL=0
export SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)
export TERMSENSE_EMBEDDED_MODEL="$model" TERMSENSE_EMBEDDED_SHA256="$pin"
export TERMSENSE_EMBEDDED_CATALOG_SHA256=$(sha256sum benchmarks/diagnosis/data/knowledge-draft-v2.json | cut -d' ' -f1)
# Intentionally use identical compiler options rather than inherit arbitrary
# target-specific flags. Path remapping applies to Rust compilation.
unset CARGO_ENCODED_RUSTFLAGS
for run in a b; do
    export CARGO_TARGET_DIR="$work/$run"
    export RUSTFLAGS="--remap-path-prefix=$repo=/termsense/source --remap-path-prefix=$CARGO_TARGET_DIR=/termsense/target"
    cargo build --release --locked --features embedded-model
    "$CARGO_TARGET_DIR/release/termsense" embedded-model-identity > "$work/$run.json"
done
mkdir -- "$output"
sha256sum "$work/a/release/termsense" "$work/b/release/termsense" > "$output/binary-sha256.txt"
rustc -vV > "$output/rustc.txt"
cargo -V > "$output/cargo.txt"
git rev-parse HEAD > "$output/source-commit.txt"
cp "$work/a.json" "$output/model-identity.json"
cmp "$work/a.json" "$work/b.json"
cmp "$work/a/release/termsense" "$work/b/release/termsense"
printf 'Independent clean target builds match byte-for-byte\n' | tee "$output/result.txt"
