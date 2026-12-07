# Third-party licenses and notices

TermSense's original source is licensed under the [MIT License](LICENSE), Copyright (c) 2026 Anuppaul. That license does not replace the licenses of incorporated dependencies.

## Rust dependencies

The exact dependency versions and registry checksums are recorded in [Cargo.lock](Cargo.lock). Direct dependencies include clap, serde, serde_json, ureq, ring, libc, and scraper; build-time dependencies are also recorded in [Cargo.toml](Cargo.toml). Transitive dependencies retain their respective upstream licenses and copyright/attribution notices. Do not assume every dependency has the same license as TermSense.

The packaging helper collects the declared license expressions, authors and upstream repository references from Cargo metadata, plus original license/copyright/notice files (including nested notice directories) from the resolved locked crate sources. The inventory also includes build-time and target-specific dependencies, some of which are absent from the distributed executable. Third-party notices are reproduced as supplied.

Generate a review bundle from a fresh checkout with the locked sources available:

```bash
python3 scripts/collect-third-party-licenses.py /absolute/path/to/new-notice-directory
```

The collector uses Cargo and Python 3. It can fetch the locked crate sources during packaging. It produces `inventory.json`, original notices organized by crate and version, and `REVIEW_REQUIRED.txt`. Entries requiring review stop packaging. The Debian package includes these under `/usr/share/doc/termsense/third-party-licenses/`. The portable archive includes them under `third-party-licenses/`. Both include this document and the project MIT license. Distribute the standalone executable together with the notices from the portable archive.

### Notices and corresponding source for this release

- `mac` 0.1.1 declares MIT or Apache-2.0 in its [original release README](https://github.com/reem/rust-mac/blob/66afc663b68a65633ea165c742b5a9c6734581c2/README.md), which credits Jonathan Reem. This distribution uses the Apache-2.0 option and includes the unchanged upstream README and the [Apache Software Foundation license text](https://www.apache.org/licenses/LICENSE-2.0.txt).
- `selectors` 0.33.0 declares MPL-2.0 and carries the [original notice in its source files](https://github.com/servo/stylo/blob/f319793c6989dba83994fbd10d560b21ad4a0c85/selectors/lib.rs). The packaged supplement is the [Mozilla license text](https://www.mozilla.org/MPL/2.0/).
- Obtain the unmodified MPL-2.0 source used for this build from the exact crates.io archives for [selectors 0.33.0](https://static.crates.io/crates/selectors/selectors-0.33.0.crate), [cssparser 0.36.0](https://static.crates.io/crates/cssparser/cssparser-0.36.0.crate), [cssparser-macros 0.6.1](https://static.crates.io/crates/cssparser-macros/cssparser-macros-0.6.1.crate), and [dtoa-short 0.3.5](https://static.crates.io/crates/dtoa-short/dtoa-short-0.3.5.crate). The published `Cargo.lock` records the SHA-256 digest of each source archive.
- Mozilla root certificate data through `webpki-roots` 1.0.12 derives from the [Common CA Database (CCADB)](https://www.ccadb.org/rootstores/usage). The crate's original attribution and CDLA-Permissive-2.0 text accompany it.
- The Rust toolchain supplies statically linked standard-library components outside Cargo's dependency inventory. Both package formats include the toolchain's original `COPYRIGHT-library.html` as `RUST-COPYRIGHT-library.html`. When staging a binary built with a different toolchain from the packaging workstation's, set `TERMSENSE_RUST_LIBRARY_NOTICE` to that build toolchain's copy.

**Before redistributing a binary:** review the exact dependency inventory, all flagged entries, the original source-level notices (including native bundled code and generated data), license alternatives and any source/attribution requirements. Obtain missing license texts from the exact upstream version and include them in the distributed notice bundle. A generated inventory or an empty review file alone is not a legal compliance determination. Keep the exact reviewed notices with the signed release assets; do not publish an incomplete bundle.

## External documentation and services

GitHub, Stack Exchange, Brave, upstream documentation and Linux package/manual references are external resources, not redistributed under TermSense's MIT license. The knowledge entries identify upstream references and label original TermSense knowledge text separately. Retrieved documentation and research evidence remain subject to their respective terms and licenses. Do not redistribute cached research as part of a release. The primary release contains no embedded model or externally downloaded model weights; separately distributed research models and fixtures require their own provenance/license review.

## Redistributors

Keep the project MIT notice and all applicable third-party notices with redistributed source and binaries, honor the applicable license terms, and record any required source or modification notices. Consult the original upstream license texts if a declaration is ambiguous. Contact the maintainers through [support](SUPPORT.md) for missing notice reports.
