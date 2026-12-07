# TermSense v0.2.0-rc.1 owner handoff

The approved candidate scope covers supported local diagnostics, authorized automatic public research and the verified narrow manual PEP 668 procedure. Scoped inspection requires separate authorization. Broader repair intelligence and neural interfaces remain experimental. Independent field accuracy remains unestablished.

The owner has approved publication without a detached Ed25519 publisher signature. No private key, public key fingerprint or signature file is required for this diagnostic release. SHA-256 checksums detect changes relative to the manifest, not independent publisher authentication. Obtain the artifacts from the official repository.

## Required release verification

- Merge the approved source into main and require successful Diagnostic CI.
- Keep the locked dependency security audit, license/notice review, reproducible package checks and native runtime/package verification.
- Build the exact tagged source using the pinned Debian 12 Rust image. Distribute the Linux amd64 Debian package, portable archive with notices, release notes, build provenance and SHA-256 manifest. Keep experimental embedded builds separate.
- Verify the checksums with `sha256sum -c --strict SHA256SUMS` in the artifact directory.

## Tag and publish

The [release workflow](../.github/workflows/release.yml) verifies and publishes the approved candidate as a GitHub prerelease. For this candidate only, the explicit [release request](../.github/release-request-rc1) authorizes automatic creation of the missing tag and prerelease after successful main Diagnostic CI. It will not replace an existing tag or release. Alternatively, an owner can push the tag manually after CI succeeds:

```bash
git fetch origin main
SOURCE_COMMIT=$(git rev-parse origin/main)
git tag -a v0.2.0-rc.1 "$SOURCE_COMMIT" -m "TermSense v0.2.0-rc.1"
git push origin refs/tags/v0.2.0-rc.1
```

The tag-triggered workflow performs the release checks and publishes the prerelease. Verify that the release points at the intended source commit, that it is marked as a prerelease, and that downloaded assets match the manifest. Do not move or reuse an existing release tag. The optional [embedded signing runbook](embedded-package-signing.md) is separate from this primary model-free release.
