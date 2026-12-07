# TermSense v0.2.0-rc.1

**Prerelease — diagnostic-only Linux terminal assistant.** This candidate replaces the historical autocomplete-focused release. It does not execute suggested repairs. Broader repair intelligence remains experimental.

## Highlights

- Local command, subcommand and option typo correction with native rejection evidence and original arguments preserved.
- Supported context-specific Git, Python, filesystem, APT, Docker, Cargo and systemd diagnostics; native command exit status and terminal passthrough preserved.
- Installed Debian package and manual-page discovery, scoped read-only investigation, typed manual suggestions and safe abstention.
- Privacy-safe, authorized public research through GitHub Issues, Stack Overflow, Ask Ubuntu and official documentation; optional extended Brave discovery.
- Bounded expiring research cache, progress display, origin-scoped page authorization, source attribution, offline mode and revocation.
- Conditional PEP 668 solution for a directly captured distribution-managed Python invocation installing one public package (optionally pinned) or one local wheel with `--no-index --no-deps`. Review prerequisites, create a new virtual environment, retry manually and verify with pip check.
- Doctor reports the active binary, Debian-installed binary and distinct PATH matches without changing installations. Fixed default Ubuntu ls alias operand handling and redundant generic PEP 668 warnings.
- Runtime and build `serde_json` upgraded to 1.0.157; RustSec RUSTSEC-2026-0649 and RUSTSEC-2026-0650 resolved on the tested tree.
- Packaging collects original dependency license and notice files from Cargo's locked sources; see [third-party notices](THIRD_PARTY_NOTICES.md).

The Debian package and portable archive include third-party licenses, original notices, and links to the exact MPL-covered source archives. Keep the notices from the portable archive with the standalone executable.

## Validation and supported scope

PR #28 merged the security-fixed tested tree into main at `6478d95`, with 11/11 development CI jobs and 11/11 PR CI jobs successful. The local report records 405 Rust tests, 71 Python tests, embedded checks, and installed shell lifecycle checks. Debian 12 and Ubuntu 24.04/26.04 package coverage; Bash and Fish automatic startup; Zsh with configured include. Fedora 43 and Arch Linux have portable runtime smoke coverage. The primary Linux amd64 bundle includes no neural model.

The last examined regression replay achieved 16/36 classification, 3/36 supported root causes, 7/36 actionable diagnoses and 2/11 verified repairs. No new independent held-out accuracy score was established. The validated PEP 668 procedure is deliberately narrow; arbitrary online repairs and legacy neural research are not promoted to stable.

## Install and verify

Use the candidate bundle from the official [release page](https://github.com/Anuppaul/termsense/releases). Verify every entry in `SHA256SUMS` before installing. The owner has approved publication without a detached publisher signature; checksums are not independent publisher authentication. The CLI reports `0.2.0-rc.1`. The documentation/notice packaging update uses Debian revision `0.2.0~rc.1-13`, superseding the local security-fixed `-12` build.

```bash
sudo apt install ./termsense_0.2.0-rc.1_amd64.deb
termsense doctor
termsense --version
```

Open a new interactive terminal. Use `termsense run -- PROGRAM ARGS` when a command is outside automatic capture. Use `termsense research-policy revoke` or `TERMSENSE_RESEARCH_OFFLINE=1` to disable research. For complete usage, privacy, cache cleanup, compatibility and removal instructions, see the [README](README.md). See the [release handoff](docs/release-completion-handoff.md) for the CI, provenance, license and checksum requirements.
