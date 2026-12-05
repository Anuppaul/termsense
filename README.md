# TermSense

**An offline-first intelligent terminal error solver for Linux.**

[![License](https://img.shields.io/github/license/Anuppaul/termsense)](LICENSE)
[![Linux](https://img.shields.io/badge/platform-Linux-1793D1?logo=linux&logoColor=white)](https://www.kernel.org/)
![Rust](https://img.shields.io/badge/core-Rust-000000?logo=rust)
![Status](https://img.shields.io/badge/status-in%20development-orange)

## A new direction

TermSense originally started as a terminal command autocomplete utility. We are now redesigning it entirely as an intelligent terminal diagnostics and repair assistant.

**Autocomplete is being discontinued.** The new TermSense will not provide command completion, ghost text, suggestion menus, or an optional legacy autocomplete mode. Instead, it will focus on understanding failed commands, investigating their causes, and helping users resolve terminal errors.

The historical v0.1.0 autocomplete release remains available for reference. The new diagnostic product is under development; autocomplete code still present in the repository will be removed during the migration.

## What TermSense aims to do

Run commands normally in your existing terminal. When a command fails, TermSense will aim to:

- Identify the error and its execution context.
- Retrieve relevant Linux-specific diagnostic knowledge.
- Investigate possible causes using bounded, read-only system probes.
- Explain the findings and distinguish confirmed, probable, and unknown causes.
- Propose a safe, evidence-backed solution.
- Verify the outcome after a user-approved repair.

### Example (planned experience)

```text
$ git push
fatal: The current branch has no upstream branch.

TermSense — Git diagnostics

Symptom: Missing upstream branch
Investigation: Inspect current branch, remotes and upstream configuration
Diagnosis: Based on collected evidence
Next step: Present a repair proposal for user approval
```

This illustrates the intended experience, not functionality available in a released build.

### Diagnostic development CLI

`analyze` and `troubleshoot` read stderr from stdin and report possible symptoms, evidence line numbers, and ordered manual checks. `investigate` can also inspect local metadata when you pass the original arguments after `--`.

```sh
printf '%s\n' 'No space left on device' | termsense analyze cp --status 1
printf '%s\n' 'fatal: unexpected error' | termsense troubleshoot git --status 1
```

`evidence-analyze` explains experimental catalog matches without loading a model. It reports the asserted input lines, possible causes, a manual verification check, confusable issues, and agreement or conflict with the core diagnostic evidence.

```sh
printf '%s\n' 'error[E0308]: mismatched types' | termsense evidence-analyze cargo --status 101
```

The result is an unconfirmed experimental hypothesis. Conflicting evidence stays unresolved, and the command performs no probes or repairs. See [evidence analysis and class support](docs/evidence-analysis.md) for the report contract and training prerequisites.

`troubleshoot` can preview a fixed public query for recognized symptoms and some unclassified errors from known tools. Sending it requires approval of that exact query. Stack Exchange results include source links, extracted diagnostic checks, and any matching checks found in separate threads from different authors.

`research-assess` ranks saved results for the supplied Linux distribution. For saved evidence with a `software_requirement` object, pass `--software` and `--software-version` to compare the installed numeric release against the candidate's `minimum` and `maximum_exclusive` bounds. The report can offer an ordered manual plan when it finds a relevant diagnostic check.

Record a failed attempt using `memory-record ISSUE SOURCE --store FILE --reviewed --failed`. Subsequent `research-assess --memory FILE --issue ISSUE` and `troubleshoot --local --memory FILE` exclude that source from new plans for the same issue.

### Reviewed solution memory

Use a private directory for the store. `memory-record ISSUE SOURCE --store FILE --reviewed --solution-stdin` accepts a JSON object with `summary`, ordered `steps`, and `verification`. It also accepts an optional sanitized `symptom_example` and an `environment` object with `distribution`, `program`, and optional `distribution_version` and `program_version`.

- `memory-lookup` returns saved solutions, source links, revisions, and recorded outcomes. Add `--environment-stdin` to flag changes against a supplied environment. Pass the saved revision to `memory-record --expect-solution-sha256` when updating notes concurrently.
- Use `memory-record --reviewed --failed` or `--reviewed --succeeded` to count outcomes you observed. The latest failed attempt withholds that source from subsequent plans.
- `memory-search` ranks reviewed examples for the same tool using an explicit expanded model and SHA-256 digest. Use `troubleshoot --local --memory FILE --memory-model MODEL --memory-model-sha256 DIGEST` to include these experimental matches with a diagnosis.
- `memory-compact --store FILE` repacks the validated store. `memory-backup --store FILE --output BACKUP` creates a private backup. `memory-restore --backup BACKUP --store RECOVERED` writes a fresh store so the original remains available for inspection.

## Architecture

```text
Command outcome
      |
Bounded capture and context extraction
      |
Deterministic classification + semantic retrieval
      |
Linux diagnostic knowledge + typed system probes
      |
Evidence-based diagnosis
      |
Safe repair proposal
      |
Explicit user approval
      |
Post-repair verification
```

## Specialized local intelligence

TermSense is designed around a hybrid Rust intelligence engine rather than a mandatory general-purpose language model.

| Component | Purpose |
| --- | --- |
| Deterministic rules | Recognize known errors and expected exit statuses |
| Compact AI encoder/classifier | Rank relevant error categories and diagnostic knowledge |
| Local knowledge base | Supply version-aware causes, diagnostic procedures and solutions |
| System probes | Collect evidence from the actual environment |
| Safety policy | Validate repair proposals and require explicit approval |

Native CPU V1 and expanded V2 have experimental inference and synthetic benchmarks. Expanded V2 supports an explicitly supplied, digest-pinned OOD calibration report. Independent field validation and production model approval remain pending.

The target is an installed diagnostic package of at most 100 MB, including required inference runtime and assets. This is an engineering goal, not a measured result or a RAM limit. Core diagnostics must remain useful offline without a GPU, Python runtime, API key or mandatory generative LLM.

## Planned diagnostic coverage

| Initial focus | Future expansion |
| --- | --- |
| Bash command lookup and common shell errors | Zsh and Fish |
| APT package failures | DNF, Pacman, Flatpak and Snap |
| Git errors | Broader developer toolchains |
| Filesystem permissions and storage | More filesystem and hardware diagnostics |
| Common network failures | Docker, SSH and systemd diagnostics |

## Security and privacy

- No automatic replay of failed commands.
- No automatic execution of AI-generated commands.
- No silent privileged changes or destructive repairs.
- Typed, allowlisted diagnostic probes with resource and time limits.
- Explicit user approval before repair actions.
- No keystroke logging or persistent raw terminal output by default.
- Local-first processing with bounded, redacted diagnostic data.
- Preserve native shell behavior, including signals, pipelines and interactive programs.
- Admit uncertainty instead of inventing explanations or fixes.

## Development status

The diagnostic product is at release-candidate stage. The documented Linux binary and Debian package include opt-in shell adapters. Field-accuracy claims and stable publication require the reviewed validation evidence described in the release process.

See [compatibility](docs/COMPATIBILITY.md) for supported paths and [release process](docs/RELEASE_PROCESS.md) for the verification and packaging commands.

## Engineering documents

- [Technical design](https://github.com/Anuppaul/termsense/blob/feat/diagnostic-core/docs/superpowers/specs/2026-12-01-terminal-intelligence-design.md)
- [Implementation plan](https://github.com/Anuppaul/termsense/blob/feat/diagnostic-core/docs/superpowers/plans/2026-12-01-terminal-intelligence.md)
- [Diagnostic development branch](https://github.com/Anuppaul/termsense/tree/feat/diagnostic-core)

## Contributing

Contributions to diagnostic fixtures, Linux error knowledge, safe probes, model evaluation, shell compatibility, security and native Rust performance are welcome. Please open an issue before making substantial architectural changes.

[Issues](https://github.com/Anuppaul/termsense/issues) · [Security policy](SECURITY.md) · [Code of conduct](CODE_OF_CONDUCT.md)

## Historical release

The original autocomplete project is documented in the [previous README](https://github.com/Anuppaul/termsense/blob/73bb9469fb8217c4cb581dfdec99b0a6f4973f42/README.md). Existing releases are available in the [release archive](https://github.com/Anuppaul/termsense/releases). They are not releases of the new diagnostic engine.

## License

MIT. See [LICENSE](LICENSE). Third-party models, datasets and dependencies retain their respective licenses.

Created and maintained by [Anuppaul](https://github.com/Anuppaul).
