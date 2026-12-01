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

MiniLM INT8, BGE-small and fastText are research candidates, to be evaluated against a lexical baseline on held-out Linux error cases. No model has been selected or benchmarked yet. A model prediction alone must never establish a confirmed root cause or authorize execution.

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

The new product is not released yet.

- [x] Product direction and engineering design documented.
- [x] Experimental deterministic classifier and manual diagnostic CLI committed on the development branch; compilation and tests remain unverified.
- [ ] Verify baseline and expand regression fixtures.
- [ ] Implement reliable command lifecycle and output capture.
- [ ] Build Linux error knowledge and semantic retrieval.
- [ ] Benchmark compact AI candidates and integrate the selected approach.
- [ ] Implement evidence-based system investigation.
- [ ] Implement safe repair planning and verification.
- [ ] Remove autocomplete code, renderer, keybindings, commands and obsolete configuration; migrate existing installations safely.
- [ ] Complete security, performance, shell compatibility and release checks.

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
