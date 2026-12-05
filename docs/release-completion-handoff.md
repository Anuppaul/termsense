# Deterministic core release handoff

## Release decision for the owner

Approve a deterministic-core-only release scope and resolve the publisher key and fingerprint in the same decision. The staged core is technically ready for that scope. It provides local diagnostics and terminal capture, preserves command output and exit status, and requires no model, GPU or daemon. Network research requires explicit authorization. The release contains no automatic repair execution. The optional experimental AI entry points retain their explicit opt-in, consensus and calibration checks. Real-world AI accuracy and production AI promotion remain subject to the independent field validation gate.

The checked-in Cargo version is `0.2.0-rc.1`. These files are candidate artifacts for an owner-approved core-only release decision at that version. A new stable version would require an explicit version and publication decision. The existing tag workflow builds fresh unsigned artifacts and uploads them automatically. For this signed artifact set, keep the tag workflow idle and authorize distribution of the exact staged files after signing and verification.

## Staged core artifacts

The Linux amd64 executable is the `termsense-linux` artifact from [Diagnostic CI #49](https://github.com/Anuppaul/termsense/actions/runs/47538232883) at source commit `a75de96e4be1f79d4821e6cddde6c43f8baa60e0`. Its artifact ZIP matched the GitHub-reported SHA-256. The executable was repackaged with `scripts/package-release.sh`. Its identity reports embedded inference disabled, and the executable matches the file in both packages byte-for-byte. The installed regular-file payload is 5,850,084 bytes. The Debian package requires `libc6 >= 2.34`. Offline smoke tests passed on Ubuntu 24.04, Debian 12, Fedora 43 and Arch. Offline package install, execution and purge passed on Ubuntu 24.04 and Debian 12.

On the staging host, the package directory is `$HOME/.cache/termsense-completion/a75de96-deterministic.yXhMV1/packages`.

| File | SHA-256 |
| --- | --- |
| `termsense_0.2.0-rc.1_amd64.deb` | `b8ff9a7c2e9244333d2e95c5274d8abf1b163cbdbdd1684e98e6dcabe008cefd` |
| `termsense_0.2.0-rc.1_linux_amd64.tar.gz` | `6bd7de611c936dc5741169ccd1ebf35b096f460916311e6315422c17854baae2` |
| `SHA256SUMS` | `6f3001176558f24c4b0eb233d80debe062f3242f0c8e435893869574dd1b6d70` |

The executable SHA-256 is `cff890424c9b86a0fb012a11bd8503d883905a33e64be6fd48e187bf35bc99f3`. Keep any experimental embedded artifacts in their own directory with their own manifest and model identity.

## Sign the exact staged core packages

The approved publisher key and independently confirmed fingerprint are required. Configure `PUBLISHER_PRIVATE_KEY` as the path to the protected Ed25519 PEM private key, `TRUSTED_PUBLISHER_PUBLIC_KEY` as the independently obtained PEM public key and `TRUSTED_PUBLISHER_SPKI_SHA256` as the independently confirmed lowercase SHA-256 fingerprint of the public key's DER SubjectPublicKeyInfo. Confirm the fingerprint through the owner's trusted channel. Keep the private key in protected storage and outside the package bundle.

Run this sequence on the trusted signing workstation after approving the release scope. It uses the same OpenSSL detached Ed25519 signature and SHA-256 manifest format as the [embedded package signing runbook](embedded-package-signing.md). Set `PACKAGE_DIR` if the exact staged files have been transferred to another location.

```bash
(
    set +x
    set -euo pipefail
    umask 077
    package_dir=$(realpath -e -- "${PACKAGE_DIR:-$HOME/.cache/termsense-completion/a75de96-deterministic.yXhMV1/packages}")
    trusted_pin=${TRUSTED_PUBLISHER_SPKI_SHA256:?Supply the independently confirmed fingerprint}
    [[ "$trusted_pin" =~ ^[0-9a-f]{64}$ ]]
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
        printf '%s  SHA256SUMS\n' '6f3001176558f24c4b0eb233d80debe062f3242f0c8e435893869574dd1b6d70' \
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

The sequence fails if a signature already exists. Send both packages, `SHA256SUMS` and `SHA256SUMS.sig` together. Preserve the confirmed public-key fingerprint with the release record. For delivery verification, authenticate the detached signature against the independently trusted Ed25519 public key, then verify both package digests with `sha256sum -c --strict SHA256SUMS`.
