# TermSense implementation plan

Design: ../specs/2026-12-01-terminal-intelligence-design.md
Branch: feat/diagnostic-core. No merge until verification.

## Task 1 — Establish baseline and regression contract
Files: Cargo.toml, src/main.rs, src/diagnosis.rs, tests/diagnostic_cli.rs.
Run cargo fmt --check and cargo test --locked; capture baseline. Add integration tests using CARGO_BIN_EXE_termsense and piped stdin for JSON output, unknown outcomes, expected grep status, 64 KiB boundary and invalid UTF-8. Add failing tests for signal-like status and misleading signatures before changing classifier. Run cargo test --locked --test diagnostic_cli; verify red, implement minimal fixes, verify green and full suite.

## Task 2 — Event and knowledge contract
Files: src/diagnosis.rs, src/diagnosis/event.rs, src/diagnosis/knowledge.rs, tests/fixtures/diagnostic/.
Define bounded event with executable identity, exit status, output and completeness flag. Distinguish symptom from cause. Test incomplete capture, multiple competing hypotheses, expected statuses and unknowns. Add versioned typed knowledge entries with source and license metadata. No commands executed by retrieval.

## Task 3 — Model benchmark
Files: benchmarks/diagnosis/README.md, benchmarks/diagnosis/cases.jsonl, benchmarks/diagnosis/evaluate.py.
Create independently reviewed labeled cases with source-group splits and unknown cases. Evaluate lexical baseline, fastText, MiniLM and BGE-small with identical inputs; report top-1/3, abstention, OOD, p95, RSS and installed bytes. Python allowed only for development. Pin model revisions, hashes and licenses. No model runtime integration before benchmark report.

## Task 4 — Native retrieval
Files: src/diagnosis/retrieval.rs, Cargo.toml, tests/retrieval.rs.
Define retrieval interface returning ranked knowledge IDs, not commands. Implement lexical baseline; add winning model behind optional feature only after benchmark. Test missing/corrupt assets, unknown inputs, deterministic tie handling and offline fallback.

## Task 5 — Capture and probes
Files: shell/termsense.bash, src/capture/, src/diagnosis/probes.rs.
Prototype shell lifecycle and optional PTY separately. Validate exit semantics, pipelines, signals, interactive programs and privacy; never replay. Add bounded typed read-only probes for Git/APT/storage/network. Test timeouts, output caps, denied access and contradictory evidence.

## Task 6 — Repair and migration
Files: src/diagnosis/repair.rs, src/diagnosis/verification.rs, shell/, scripts/, docs/.
Represent proposals as typed actions with explicit approval. Never execute arbitrary retrieved text. Validate postconditions. Keep autocomplete until migration and uninstall tests pass.

## Final gate
cargo fmt --check; cargo test --locked; cargo clippy --all-targets --locked -- -D warnings; cargo build --release --locked; bash scripts/check-local.sh. Run real Bash integration suite and measure installed package bytes/RSS. Review all changes before merge.

## Review focus
Untrusted terminal output, ambiguous exit status, shell semantics, secret leakage, probe timeouts, model artifacts, license compliance, unsupported architecture, and unsafe repair proposals.

## Execution ledger
- Design and plan recorded on feature branch.
- Local toolchain unavailable in current environment; baseline verification and RED/GREEN execution blocked. Do not label implementation or model benchmark complete.
- User-provided verification at 50544da: 13 Rust tests passed; clippy, release build, installer and Debian release gate passed.
- User-provided verification at 8da9339: 19 Rust tests passed; clippy, release build, installer and Debian release gate passed; structured APT knowledge output inspected.
- Retrieval RED at 8b96638: 6 integration tests failed because retrieve was not implemented, as expected.
- Ruling: deliver the native lexical baseline before model evaluation so it can be measured on identical inputs; smoke fixtures overlap the corpus and must not be interpreted as held-out accuracy.
- Retrieval implementation and synthetic smoke evaluator committed; GREEN, full Rust suite and benchmark execution remain pending on user's Linux machine. Existing diagnose knowledge is still separate from retrieval corpus. No AI model selected.
