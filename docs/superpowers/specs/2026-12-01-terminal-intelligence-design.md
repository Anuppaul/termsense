# TermSense offline diagnostic intelligence — design

Status: development design; no release or benchmark claims.

## Intent and requirements
Replace autocomplete as the primary product direction with evidence-driven Linux terminal diagnosis. Preserve the released v0.1 experience until migration is validated. Initial scope: Ubuntu/Bash; native Rust runtime, no mandatory network, Python, GPU, or generative model. Target installed footprint <=100 MB including inference runtime and assets (measure separately from peak RSS). Unknown errors must be admitted, not guessed.

## Approaches
1. Rules only: deterministic and cheap, limited semantic recall; required baseline.
2. Quantized encoder + retrieval + typed probes: recommended, consistent with the user's approved hybrid direction; model ranks candidate knowledge, never authorizes repairs.
3. Tiny generative LLM: optional future research; not required, poor fit for safety-critical decisions and footprint.

## Boundaries
Capture -> bounded event -> classification -> retrieval -> typed probes -> evidence -> diagnosis -> repair proposal -> explicit approval -> verification.
Capture must not replay commands, record keystrokes, persist raw output by default, or alter pipeline status or shell semantics. Start with manual stdin diagnostic CLI; evaluate shell hooks + optional PTY separately. Shell hooks alone do not capture arbitrary stderr. Treat output as untrusted; no terminal control sequences in rendered evidence, no dynamic shell eval, no automatic repair. Nonzero status can be expected; incomplete or ambiguous events must be marked unknown. Probe execution requires typed allowlist, resource/time limits, and no privilege escalation by default. Never report root cause confirmed solely from similarity or symptom matching.

## Model evaluation
Compare lexical baseline, fastText, INT8 MiniLM and quantized BGE-small using identical source-grouped held-out fixtures. Record exact model revision, artifact hashes, license, preprocessing, CPU and architecture compatibility. Keep benchmark labels and retrieval corpus separate; avoid near-duplicate leakage. Measure top-1 and top-3 recall, abstention precision/coverage, OOD false acceptance, p50/p95 latency, peak RSS, installed bytes. No model selected until measured; prefer simplest passing baseline. No automatic downloads at runtime by default. Verify redistribution licenses and attribution.

## Initial acceptance criteria
- Existing CLI and release behavior unchanged.
- Manual diagnosis handles success, expected grep non-match, known signatures and unknowns without executing commands.
- Bounded input; no raw output echoed or persisted.
- Knowledge retrieval returns hypotheses, not confirmed causes; failed or absent probes cannot produce confirmed diagnosis.
- All later repair actions require user approval; verifier distinguishes failure, success and inconclusive.
- Test release binary under real Bash for signals, TTY programs, redirection, pipelines, &&/||, multiple sessions and sensitive prompts before enabling automatic capture.
- Run cargo fmt --check, cargo test --locked, cargo clippy --all-targets --locked -- -D warnings, cargo build --release --locked and project local checks before merge.

## Engineering decisions
Retain existing feature branch; no main merge or autocomplete removal during foundation work. Start with deterministic contract and fixtures before integrating dependencies or models. All numeric footprint and latency goals remain targets until benchmarked.
