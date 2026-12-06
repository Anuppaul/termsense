# Security Policy

## Supported versions

Security fixes are currently targeted at the latest released TermSense version and the current `main` branch.

| Version | Supported |
| --- | --- |
| 0.2.0-rc.1 | Diagnostic release candidate |
| 0.1.x | Historical autocomplete release |
| Older unreleased snapshots | Best effort |

## Reporting a vulnerability

Please do **not** open a public issue for a vulnerability that could expose user data, execute commands unexpectedly, cross a trust boundary, or compromise the local machine.

Use GitHub's private security advisory flow for this repository:

https://github.com/Anuppaul/termsense/security/advisories/new

Include, when available:

- affected TermSense version/commit;
- Linux/Bash environment;
- reproduction steps;
- expected vs actual behavior;
- security impact;
- whether command execution is possible;
- whether sensitive local data can be exposed or persisted;
- a minimal proof of concept that avoids real secrets.

Please remove passwords, access tokens, private SSH material, personal paths, and other unrelated sensitive information.

## Diagnostic privacy and trust boundaries

- Default diagnosis is local. It has no telemetry or required network access.
- Command capture forwards native outputs and uses bounded stderr evidence. Package-managed interactive startup enables only narrow command shapes and leaves ordinary shell scripts alone. Automatic capture does not authorize metadata inspection, probes, or network access. Interactive passthrough keeps direct terminal descriptors.
- Supported contextual metadata inspection requires an explicit root. Treat local observations as current evidence and diagnostic hypotheses as unconfirmed. Repairs are manual.
- Automatic web research stays offline until the user accepts first-use multi-source consent, explicitly chooses automatic routing, approves an exact query, or grants the built-in public error categories for one provider. Existing single-provider grants never widen automatically. Use `termsense research-policy revoke` to invalidate grants or `TERMSENSE_RESEARCH_OFFLINE=1` to override automatic research. The explicit CLI retains exact-query approval. Only code-owned phrases are sent by automatic capture. No captured text, paths, arguments, or environment values are sent. Expanded automatic scope version 2 adds fixed official documentation URLs and optional Brave Search; it invalidates old grants until the user explicitly renews them. The optional Brave API key is sent only to the fixed Brave endpoint as an authentication header. It is never logged or stored by TermSense. Search-result URLs are not fetched. The Brave cache stores throttle metadata only.
- Native HTTPS requests use fixed provider endpoints, no redirects, public-address checks, response limits and a deadline. Cached online evidence is private, bounded and expires. Online text is treated as untrusted. The terminal emits validated source links and code-owned manual checks, without running commands from results or saving them as reviewed repairs.
- Reviewed memory is stored at a user-chosen local path. Use a private directory and sanitize notes before saving or sharing them.
- Legacy model research is explicit and uses pinned artifact digests. The primary release ships without a model.
- Authenticate the detached Ed25519 manifest signature using a publisher key fingerprint confirmed through a separate trusted channel. Check all file digests after signature verification. See the [owner handoff](docs/release-completion-handoff.md).

## Disclosure process

After receiving a private report, maintainers will attempt to:

1. reproduce and assess the issue;
2. determine affected versions;
3. prepare a fix and regression coverage;
4. release the fix;
5. coordinate public disclosure when appropriate.

Response times are best effort; TermSense is currently maintained as an open-source project rather than a staffed security service.
