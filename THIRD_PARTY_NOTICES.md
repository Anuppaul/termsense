# Third-party licenses and notices

TermSense's original source is licensed under the [MIT License](LICENSE), Copyright (c) 2026 Anuppaul. That license does not replace the licenses of incorporated dependencies.

## Rust dependencies

The exact dependency versions and registry checksums are recorded in [Cargo.lock](Cargo.lock). Direct dependencies include clap, serde, serde_json, ureq, ring, libc, and scraper; build-time dependencies are also recorded in [Cargo.toml](Cargo.toml). Transitive dependencies retain their respective upstream licenses and copyright/attribution notices. Do not assume every dependency has the same license as TermSense.

The packaging helper collects the declared license expressions, authors and upstream repository references from Cargo metadata, plus original license/copyright/notice files (including nested notice directories) from the resolved locked crate sources. It includes build-time and target-specific dependencies conservatively; inclusion does not imply that each crate is linked into the distributed executable. No third-party license text is relicensed or rewritten.

Generate a review bundle from a fresh checkout with the locked sources available:

```bash
python3 scripts/collect-third-party-licenses.py /absolute/path/to/new-notice-directory
```

The helper requires Cargo and Python 3. It may retrieve missing locked crate sources through Cargo; these are build/packaging requirements, not runtime requirements. It produces `inventory.json`, original notices organized by crate and version, and `REVIEW_REQUIRED.txt`. The Debian package includes these under `/usr/share/doc/termsense/third-party-licenses/`; the portable archive includes `third-party-licenses/`. Both include this document and the project MIT license.

**Before redistributing a binary:** review the exact dependency inventory, all flagged entries, the original source-level notices (including native bundled code and generated data), license alternatives and any source/attribution requirements. Obtain missing license texts from the exact upstream version and include them in the distributed notice bundle. A generated inventory or an empty review file alone is not a legal compliance determination. Keep the exact reviewed notices with the signed release assets; do not publish an incomplete bundle.

## External documentation and services

GitHub, Stack Exchange, Brave, upstream documentation and Linux package/manual references are external resources, not redistributed under TermSense's MIT license. The knowledge entries identify upstream references and label original TermSense knowledge text separately. Retrieved documentation and research evidence remain subject to their respective terms and licenses. Do not redistribute cached research as part of a release. The primary release contains no embedded model or externally downloaded model weights; separately distributed research models and fixtures require their own provenance/license review.

## Redistributors

Keep the project MIT notice and all applicable third-party notices with redistributed source and binaries, honor the applicable license terms, and record any required source or modification notices. Consult the original upstream license texts if a declaration is ambiguous. Contact the maintainers through [support](SUPPORT.md) for missing notice reports.
