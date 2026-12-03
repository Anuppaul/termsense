#!/usr/bin/env bash
# A detached Ed25519 signature authenticates a manifest only with a trusted
# public key obtained independently. No key generation or publication here.
set -euo pipefail
directory=$(cd -- "${1:?Package directory required}" && pwd)
key=$(realpath -- "${2:?Trusted Ed25519 public key required}")
signature=$(realpath -- "${3:?Detached signature required}")
# Verify signature before inspecting archive bytes. Reject arbitrary paths.
openssl pkeyutl -verify -pubin -inkey "$key" -rawin \
    -in "$directory/SHA256SUMS" -sigfile "$signature"
python3 - "$directory" <<'PY'
import hashlib, re, sys
from pathlib import Path
root = Path(sys.argv[1])
manifest = root / "SHA256SUMS"
if manifest.stat().st_size > 4096:
    raise SystemExit("Oversized manifest")
lines = manifest.read_text(encoding="ascii").splitlines()
if len(lines) != 2:
    raise SystemExit("Expected exactly two package entries")
seen = set()
for line in lines:
    match = re.fullmatch(r"([0-9a-f]{64})  (termsense-embedded_[A-Za-z0-9.-]+_(?:amd64|arm64)\.(?:deb|tar\.gz))", line)
    if not match:
        raise SystemExit("Invalid package manifest")
    expected, name = match.groups()
    suffix = "deb" if name.endswith(".deb") else "tar.gz"
    if suffix in seen:
        raise SystemExit("Duplicate package type")
    seen.add(suffix)
    path = root / name
    if path.is_symlink() or not path.is_file():
        raise SystemExit("Invalid package file")
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024*1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != expected:
        raise SystemExit("Package checksum mismatch")
print("Signature and package checksums verified")
PY
