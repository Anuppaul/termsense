# Native web research implementation plan

> **For agentic workers:** Use superpowers:executing-plans or subagent-driven-development, with test-driven development.

**Goal:** Add optional, browser-independent research for unknown terminal errors without weakening offline diagnosis or exposing raw terminal data.

**Architecture:** Local classification and retrieval remain the default. A separate research request builder maps recognized public error concepts into a bounded, allowlisted query. Explicit user approval is required before transport. Providers return attributed untrusted evidence, never executable repairs.

**Tech stack:** Rust, serde, existing CLI; later HTTPS transport with bounded timeouts. No browser runtime.

## Task 1 — Offline query preview
- Add tests/web_query.rs for query preview, known command family, unknown family, secret removal, and no network or automatic repair.
- Run cargo test --locked --test web_query; expect missing subcommand.
- Implement termsense research-preview PROGRAM reading bounded stdin. Return JSON with query or null, requires_approval=true, network_used=false. Use only curated public terms; never copy arbitrary raw output or program paths into queries.
- Run full Rust suite and release gate.

## Task 2 — Provider transport
- Add explicit research command with approval of the exact query. GitHub and Stack Exchange are initial provider candidates; general search optional with configured credentials.
- Test using local HTTP fixtures before live calls. Enforce HTTPS in production, host allowlists, bounded redirects, response size, timeout, rate-limit handling, no automatic retries on quota exhaustion, no credential logging.
- Return source URL, title, source type, retrieval time and bounded evidence. Treat content as untrusted; no dynamic command execution.
- Default browser fallback is an explicit action, not a dependency.

## Task 3 — Semantic evaluation
- Keep lexical baseline. Compare fastText, MiniLM and BGE on independently labeled held-out cases, with unknown rejection, warm latency, RSS and full installed bytes.
- Model ranks evidence only; no invented root causes or automatic repair. No model selected before results.

## Review focus
Secret-bearing paths and tokens, malicious web text, redirect to private address, ambiguous errors, provider outage, excessive responses, attribution, and version compatibility.

## Ledger
- User approved native web research plus optional local AI and browser fallback.
- Prior user verification: 25 Rust tests and release gate passed; synthetic lexical smoke 23/23; binary 1294136 bytes. Not held-out accuracy.
- Query preview precedes networking to constrain outbound data. Cost: unrecognized errors require manual query selection until a reviewed sanitizer or structured extraction is available.
