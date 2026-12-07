# Optional signing of the embedded package manifest

This runbook is optional and applies only when a maintainer explicitly chooses to sign a separately distributed experimental embedded package. It is not a prerequisite for the primary diagnostic release.

Run the signing commands from the repository root on a trusted workstation with OpenSSL 3 and Python 3. Use the final package directory from `scripts/package-embedded.sh`. It contains the `.deb`, portable `.tar.gz`, and `SHA256SUMS`. Both archives carry the executable and its compiled `model-identity.json`.

The release authority supplies the authorized Ed25519 private key and independently confirms the public key fingerprint. Keep the private key in protected storage outside the repository and package directory. Put only the detached signature, manifest, and packages in the distribution bundle. If optional signing is requested, wait until the authorized key and confirmed fingerprint are available. Do not claim an unsigned artifact is signed.

Set `PACKAGE_DIR` to the final package directory, `PUBLISHER_PRIVATE_KEY` to the protected PEM key path, `TRUSTED_PUBLISHER_PUBLIC_KEY` to the independently obtained PEM public key path, and `TRUSTED_PUBLISHER_SPKI_SHA256` to the maintainer-confirmed lowercase SHA-256 digest of that key's DER SubjectPublicKeyInfo.

```bash
(
    set -euo pipefail
    umask 077
    package_dir=$(realpath -e -- "${PACKAGE_DIR:?}")
    confirmed_pin=${TRUSTED_PUBLISHER_SPKI_SHA256:?}
    [[ "$confirmed_pin" =~ ^[0-9a-f]{64}$ ]]
    work=$(mktemp -d -- "$package_dir/.signing.XXXXXXXX")
    trap 'rm -rf -- "$work"' EXIT
    openssl pkey -pubin -in "${TRUSTED_PUBLISHER_PUBLIC_KEY:?}" -pubout \
        -out "$work/publisher-public.pem"
    public_pin=$(openssl pkey -pubin -in "$work/publisher-public.pem" -pubout -outform DER \
        | sha256sum | cut -d' ' -f1)
    [[ "$public_pin" == "$confirmed_pin" ]]

    openssl pkeyutl -sign -rawin -inkey "${PUBLISHER_PRIVATE_KEY:?}" \
        -in "$package_dir/SHA256SUMS" -out "$work/SHA256SUMS.sig"
    bash scripts/verify-embedded-packages.sh "$package_dir" \
        "$work/publisher-public.pem" "$work/SHA256SUMS.sig"
    chmod 0644 "$work/SHA256SUMS.sig"
    ln -T -- "$work/SHA256SUMS.sig" "$package_dir/SHA256SUMS.sig"
)
```

The signing step saves `SHA256SUMS.sig` after successful verification, and fails if that name already exists. Recheck the detached signature and both archive digests after delivery using the independently trusted public key.

```bash
bash scripts/verify-embedded-packages.sh "$PACKAGE_DIR" \
    "$TRUSTED_PUBLISHER_PUBLIC_KEY" "$PACKAGE_DIR/SHA256SUMS.sig"
```

A valid signature authenticates the archive manifest. Independent model approval and release authorization remain separate release gates.
