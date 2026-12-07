# Diagnostic release process

## Verify the source

Use the verified branch commit. Run `bash scripts/release-readiness.sh`, `bash tests/embedded_model.sh`, `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s benchmarks/diagnosis` with NumPy available, and `cargo audit --deny warnings` against a current advisory database. Confirm Diagnostic CI on that commit. Its runtime matrix covers Ubuntu, Debian, Fedora, and Arch. Verify the exact staged primary Debian package offline on Debian and Ubuntu, with fresh PTYs, an upgrade from the previous Debian revision, and removal checks.

The primary candidate ships the deterministic core and model-free automatic diagnosis for supported terminal commands. Context inspection and automatic live research remain explicitly authorized. Verify the installed offline policy in CI and record live-provider evidence from an explicitly authorized local PTY test. Neural interfaces remain available for research. Independent field claims and neural promotion still require approved disjoint field evidence, including at least 95% independent known accuracy and at most 5% independent false acceptance for promotion.

## Stage exact artifacts

Build the locked amd64 executable twice from clean source using the pinned Debian 12 Rust image in the release workflow. Use identical toolchain settings, compare executable bytes, and record the source commit, image digest, compiler versions, lockfile digest, and package payload. Package each executable with the commit timestamp and compare the archives byte-for-byte.

```bash
TERMSENSE_RELEASE_BINARY=/absolute/path/to/portable/termsense \
  bash scripts/package-release.sh /absolute/path/to/new-output
(cd /absolute/path/to/new-output && sha256sum -c --strict SHA256SUMS)
```

Packaging requires Python 3 and the locked Cargo dependency sources. Both formats include the original MIT license and a generated third-party inventory and notice directory. Before signing or distributing, review the actual generated files, `REVIEW_REQUIRED.txt`, and the exact upstream versions for any missing licenses, native code notices or source obligations. Follow [third-party notices](../THIRD_PARTY_NOTICES.md). If the review finds omissions, correct the collection and rebuild/verify both formats before signing.

Stage the standalone executable alongside the archives, release notes, and provenance. Include these files in the final manifest. Keep embedded-model builds outside the primary artifact set.

## Publish the candidate after owner approval

Follow the [owner handoff](release-completion-handoff.md) to approve scope, sign and verify the manifest, integrate the verified commit, and create the annotated candidate tag. The tag verification job can independently build and check its artifacts. The publishing job skips `v0.2.0-rc.1`. Upload the exact owner-signed bundle to a draft GitHub prerelease and check the downloadable filenames and digests before publishing. Verify the tag target, prerelease flag, signature, and checksums after publication.
