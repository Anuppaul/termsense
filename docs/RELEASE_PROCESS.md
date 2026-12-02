# Release process

The published `v0.1.0` is the historical autocomplete release. The diagnostic application uses a separate release-candidate version. A GitHub tag matching the Cargo version is required to publish.

## Verify the candidate

Run `bash scripts/release-readiness.sh` from the repository root. It checks formatted Rust, tests, Clippy, shell adapters, install and uninstall behavior, package contents, and SHA-256 checksums. Run `cargo audit --deny warnings` against an up-to-date RustSec advisory database. The CI runtime matrix runs the portable binary offline on Ubuntu, Debian, Fedora, and Arch containers.

Stable model approval requires independently sourced, human-reviewed positive and negative observations with disjoint source groups for training, calibration, and validation. Retain the dataset identity, model digest, per-class results, held-out known accuracy, and held-out false acceptance. The stable engineering targets are at least 95% independent known accuracy and at most 5% independent false acceptance. Keep experimental models under explicit controls until these measurements support approval.

## Package

Build in the Debian 12 Rust container used by the release workflow. Packaging on a newer host can raise the binary's GLIBC requirement.

```bash
TERMSENSE_RELEASE_BINARY=/absolute/path/to/portable/termsense \
  bash scripts/package-release.sh dist
(cd dist && sha256sum -c SHA256SUMS)
```

The Debian package uses the binary's GLIBC requirement and packages Bash, Zsh, and Fish adapters under `/usr/share/termsense`. The Linux tarball includes the same adapters in `shell/`. Users opt in by sourcing the appropriate file. A source install saves one previous binary when its contents change. Restore it with `scripts/install.sh --prefix DIRECTORY --rollback`. Package-level downgrades use the saved previous package through the distribution package manager.

## Publish after final verification

Reconcile `main`, verify the intended commit and documentation, and create an annotated tag matching Cargo metadata. The workflow checks that the tagged commit is reachable from `main`, runs release verification and the distro matrix, then publishes matching artifacts. Tags containing a prerelease suffix are published as GitHub prereleases.

After publication verify tag identity, release status, filenames and checksums. Use a new tag for any correction to an already published release.
