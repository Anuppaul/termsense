#!/usr/bin/env bash
# A detached Ed25519 signature authenticates a manifest only with a trusted
# public key obtained independently. No key generation or publication here.
set -euo pipefail
directory=$(cd -- "${1:?Package directory required}" && pwd)
key=$(realpath -- "${2:?Trusted Ed25519 public key required}")
signature=$(realpath -- "${3:?Detached signature required}")
work=$(mktemp -d)
manifest="$work/SHA256SUMS"
trusted_der="$work/publisher.der"
trap 'rm -f -- "$manifest" "$trusted_der"; rmdir -- "$work"' EXIT
python3 - "$directory/SHA256SUMS" "$manifest" <<'PY'
import os, stat, sys
from pathlib import Path
source, snapshot = sys.argv[1:]
with os.fdopen(os.open(source, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as stream:
    if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
        raise SystemExit("Expected a regular manifest file")
    contents = stream.read(4097)
if len(contents) > 4096:
    raise SystemExit("Oversized manifest")
Path(snapshot).write_bytes(contents)
PY
openssl pkey -pubin -in "$key" -pubout -outform DER -out "$trusted_der"
# RFC 8410 SubjectPublicKeyInfo for Ed25519 has this fixed DER prefix and a 32-byte key.
if [[ $(wc -c < "$trusted_der") != 44 ||
      $(od -An -tx1 -N12 "$trusted_der" | tr -d ' \n') != 302a300506032b6570032100 ]]; then
    printf '%s\n' 'Expected an Ed25519 public key' >&2
    exit 1
fi
# Verify and parse the same bounded snapshot before inspecting archive bytes.
openssl pkeyutl -verify -pubin -keyform DER -inkey "$trusted_der" -rawin \
    -in "$manifest" -sigfile "$signature"
python3 - "$directory" "$manifest" <<'PY'
import hashlib, os, re, stat, sys
from pathlib import Path
root = Path(sys.argv[1])
manifest = Path(sys.argv[2])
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
    digest = hashlib.sha256()
    try:
        package_fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except OSError as error:
        raise SystemExit("Invalid package file") from error
    with os.fdopen(package_fd, "rb") as stream:
        if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
            raise SystemExit("Invalid package file")
        for chunk in iter(lambda: stream.read(1024*1024), b""):
            digest.update(chunk)
    if digest.hexdigest() != expected:
        raise SystemExit("Package checksum mismatch")
print("Signature and package checksums verified")
PY
