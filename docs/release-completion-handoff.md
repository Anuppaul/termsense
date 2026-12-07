# TermSense v0.2.0-rc.1 owner handoff

The approved candidate scope covers the deterministic offline core, supported local diagnostics, authorized automatic public research, and the verified narrow manual PEP 668 procedure. Scoped context inspection requires separate authorization. Keep broader repair intelligence and neural interfaces experimental. Review the dependency notices in both rebuilt package formats per [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) before signing. Do not publish an incomplete or unsigned bundle. Controlled evidence covers 68 known and 63 unknown cases across 25 fixture families and 12 domains. The 349 pending field cases have zero human approvals and field accuracy is unmeasured. See the [accuracy and performance evidence](verification/2026-12-06-accuracy-closure.md).

Use the source commit, payload size, CI evidence and paths from the replacement candidate report and build provenance. The previous staging bundle was superseded after the live research and automatic diagnosis workflows were unified and its manifest must be retired. Primary artifacts are the Linux amd64 executable, Debian package, portable archive, notes, build provenance and checksum manifest. Keep embedded-model artifacts separate.

## Sign the staged candidate

The approved publisher key and independently confirmed fingerprint are required. Configure `PUBLISHER_PRIVATE_KEY` as the path to the protected Ed25519 PEM private key, `TRUSTED_PUBLISHER_PUBLIC_KEY` as the independently obtained PEM public key and `TRUSTED_PUBLISHER_SPKI_SHA256` as the independently confirmed lowercase SHA-256 fingerprint of the public key's DER SubjectPublicKeyInfo. Confirm the fingerprint through the owner's trusted channel. Keep the private key in protected storage and outside the package bundle.

Run this sequence on the trusted signing workstation after approving the release scope. It uses the same OpenSSL detached Ed25519 signature and SHA-256 manifest format as the [embedded package signing runbook](embedded-package-signing.md). Set `PACKAGE_DIR` to the exact bundle directory and `RELEASE_MANIFEST_SHA256` to the digest from the release preparation report, obtained independently of the bundle. To calculate a fingerprint from the separately obtained public PEM, run `openssl pkey -pubin -in "$TRUSTED_PUBLISHER_PUBLIC_KEY" -pubout -outform DER | sha256sum`. Compare it with the owner-confirmed fingerprint through a trusted channel before setting the fingerprint variable.

```bash
(
    set +x
    set -euo pipefail
    umask 077
    package_dir=$(realpath -e -- "${PACKAGE_DIR:?Supply the staged bundle directory}")
    trusted_pin=${TRUSTED_PUBLISHER_SPKI_SHA256:?Supply the independently confirmed fingerprint}
    manifest_pin=${RELEASE_MANIFEST_SHA256:?Supply the exact staged manifest digest}
    [[ "$trusted_pin" =~ ^[0-9a-f]{64}$ && "$manifest_pin" =~ ^[0-9a-f]{64}$ ]]
    work=$(mktemp -d -- "$package_dir/.signing.XXXXXXXX")
    cleanup() {
        for file in "$work/publisher.der" "$work/SHA256SUMS.sig"; do
            if [[ -f "$file" ]]; then unlink -- "$file"; fi
        done
        rmdir -- "$work"
    }
    trap cleanup EXIT

    openssl pkey -pubin -in "${TRUSTED_PUBLISHER_PUBLIC_KEY:?}" -pubout -outform DER \
        -out "$work/publisher.der"
    [[ $(wc -c < "$work/publisher.der") == 44 ]]
    [[ $(od -An -tx1 -N12 "$work/publisher.der" | tr -d ' \n') == 302a300506032b6570032100 ]]
    actual_pin=$(sha256sum "$work/publisher.der" | cut -d' ' -f1)
    [[ "$actual_pin" == "$trusted_pin" ]]
    printf 'Confirmed publisher SPKI SHA-256 %s\n' "$actual_pin"

    (
        cd -- "$package_dir"
        [[ -f SHA256SUMS && ! -L SHA256SUMS ]]
        printf '%s  SHA256SUMS\n' "$manifest_pin" \
            | sha256sum -c --strict -
        sha256sum -c --strict SHA256SUMS
        openssl pkeyutl -sign -rawin -inkey "${PUBLISHER_PRIVATE_KEY:?}" \
            -in SHA256SUMS -out "$work/SHA256SUMS.sig"
        openssl pkeyutl -verify -pubin -keyform DER -inkey "$work/publisher.der" -rawin \
            -in SHA256SUMS -sigfile "$work/SHA256SUMS.sig"
        sha256sum -c --strict SHA256SUMS
        chmod 0644 "$work/SHA256SUMS.sig"
        ln -T -- "$work/SHA256SUMS.sig" SHA256SUMS.sig
    )
)
```

The sequence fails if a signature already exists. Distribute every manifest entry, `SHA256SUMS` and `SHA256SUMS.sig` together. Preserve the confirmed public-key fingerprint with the release record. For delivery verification, authenticate the detached signature against the independently trusted Ed25519 public key, then verify all listed digests with `sha256sum -c --strict SHA256SUMS`.

## Integrate, tag, and publish after approval

1. Merge the verified branch through repository review. Verify the staged source commit is reachable from `origin/main`.
2. Tag that exact staged commit, using its full identity from the provenance. The release workflow's publish job skips this candidate.

   ```bash
   git fetch origin main &&
   git merge-base --is-ancestor "${SOURCE_COMMIT:?Use the full staged commit}" origin/main &&
   git tag -a v0.2.0-rc.1 "$SOURCE_COMMIT" -m "TermSense v0.2.0-rc.1" &&
   git push origin refs/tags/v0.2.0-rc.1
   ```

3. From the verified signed bundle directory, create a draft prerelease after the tag verification job passes.

   ```bash
   gh release create v0.2.0-rc.1 --repo Anuppaul/termsense --verify-tag --draft --prerelease \
     --title 'TermSense v0.2.0-rc.1' --notes-file RELEASE_NOTES_v0.2.0-rc.1.md \
     termsense termsense_0.2.0-rc.1_amd64.deb termsense_0.2.0-rc.1_linux_amd64.tar.gz \
     RELEASE_NOTES_v0.2.0-rc.1.md BUILD-PROVENANCE.json SHA256SUMS SHA256SUMS.sig
   ```

4. Verify the draft's assets and tag against the signed bundle. Publish it as a prerelease after owner approval.
