# Contributing to TermSense

Welcome! TermSense is an MIT-licensed, native Rust terminal diagnostic assistant for Linux. No paid API, GPU or language model is required for normal development. Contributions from beginners, Linux users, experienced systems programmers, testers and documentation writers are welcome.

## Get involved

Start at the [contributor invitation](https://github.com/Anuppaul/termsense/issues/31), choose a [good first issue](https://github.com/Anuppaul/termsense/labels/good%20first%20issue) or [help wanted issue](https://github.com/Anuppaul/termsense/labels/help%20wanted), and comment on the issue before starting substantial work. No personal contact details are required.

Current priorities are real terminal reproduction, contextual syntax accuracy, installed knowledge discovery, shell compatibility, authorized web evidence and reliable manual guidance. The v0.1.0 autocomplete UI is historical, not the current contribution target. Broader repair intelligence remains experimental. Please discuss large changes before implementing them.

## Development setup

Use Linux, Git, Rust/Cargo with rustfmt and Clippy, and Bash. For package tests, use Debian/Ubuntu with Python 3, NumPy, dpkg-deb, fish, zsh and the dependencies described in the [release process](docs/RELEASE_PROCESS.md). The pinned Debian CI environment is the reference.

```bash
git clone https://github.com/Anuppaul/termsense.git
cd termsense
cargo fmt --check
cargo test --locked --no-default-features
cargo clippy --locked --all-targets --no-default-features -- -D warnings
cargo build --release --locked --no-default-features
```

For a source build smoke test, run `target/release/termsense doctor` and `target/release/termsense run -- ls /nonexistent_termsense_example` on a disposable test system. Explicit capture preserves the native failure status. See [compatibility](docs/COMPATIBILITY.md) for automatic shell integration.

For full validation, run the existing checks:

```bash
bash scripts/release-readiness.sh
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s benchmarks/diagnosis
cargo audit --deny warnings
```

Install cargo-audit if needed. GitHub Diagnostic CI runs on pull requests and configured branches. Release tags and publication are reserved for maintainers. A failing release gate must not be bypassed.

## Project invariants

- Never execute a suggested repair automatically.
- Preserve original native command output, exit status and supported signal behavior.
- Keep the normal diagnostic core local-first; no mandatory model, daemon or telemetry.
- Do not upload raw terminal output, private operands, credentials or shell history. Preserve existing research policy, offline/revocation controls and origin authorization.
- Local observation requires the appropriate explicit scope. Do not run arbitrary target commands as discovery probes.
- Treat online text as untrusted evidence. Retain uncertainty, abstention and manual verification where required.
- Preserve existing shell integration, packaging, license notices and dependency security checks.

## Make a contribution

1. Fork the repository and create a focused branch.
2. Reproduce the issue and explain expected versus actual behavior.
3. Add a minimal regression test when changing behavior; include negative or ambiguous cases where appropriate.
4. Run applicable checks and report exact commands and outcomes. Say which checks you could not run.
5. Open a pull request linking the issue, describing before/after behavior and limitations.

Do not add unrelated architecture, dependencies or benchmark-specific hardcoding. Keep documentation current. Do not commit caches, private logs, model weights, tokens or machine-specific data.

## Help without writing Rust

Report a reproducible failure with the Linux distribution/version, architecture, shell, TermSense version, sanitized command, native exit status and TermSense output. Use disposable fixtures and never expose passwords, tokens, private hostnames or customer data. Documentation and compatibility reports are valuable contributions.

## Security and licensing

Report vulnerabilities privately as described in [SECURITY.md](SECURITY.md), rather than through public issues. Contributions must respect the [MIT license](LICENSE), [third-party notices](THIRD_PARTY_NOTICES.md) and [code of conduct](CODE_OF_CONDUCT.md). Discuss new dependencies or externally sourced material before adding them.

For support see [SUPPORT.md](SUPPORT.md); for decision-making see [GOVERNANCE.md](GOVERNANCE.md).
