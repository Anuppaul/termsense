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
- Terminal syntax corrections are display-only and require a native parser rejection of the original token. Command operands remain local. Online syntax fallback uses fixed phrases for supported tools and the rejection category. No argument is copied into a search query.
- Dynamic webpage retrieval needs an independent `research-policy webpage-session https://HOST` grant. One validated same-origin redirect is permitted within the request and time budgets. DNS answers are checked before connecting, and TLS uses only the validated addresses. The transport uses no proxy or credentials, and rejects private addresses, query strings and oversized responses. Cached content still requires a valid grant. Revocation and the offline override cover webpage grants.
- Active investigation uses a fixed observation budget. Local path checks require the directory grant. A read-only filesystem grant does not authorize launching tools, probing endpoints, or inspecting private process environment values. Manual action records describe a target and verification attempt for the operator.
- `--observe-root` authorizes read-only post-failure observations within one absolute directory. Follow-up observations use scoped file descriptors, reject symlinks and unsafe file types, and bound directory and file-header reads. A proposed input substitution changes no file and requires the user to review the original command's effects.
- Dynamic command knowledge reads trusted installed package metadata and package-owned documentation. Discovery never invokes the unknown command for help or version output. Corrections retain the original arguments and require compatible evidence. External text is never executed.
- Supported interactive terminals search GitHub Issues, Stack Exchange and the fixed official documentation catalog by default on eligible failures. Use `termsense research-policy revoke` to turn off research or `TERMSENSE_RESEARCH_OFFLINE=1` to override it for the shell. Single-provider and exact-query settings retain their scope, and obsolete or invalid policies fail closed. Automatic queries use code-owned phrases, corroborated public product identity, bounded public version prefixes and allowlisted public error identifiers. Captured text, paths, arguments and environment values stay local. Explicit extended routing with `termsense research-policy auto` can send the optional Brave API key as an authentication header to the fixed Brave endpoint. TermSense never logs or stores the key. TermSense does not fetch arbitrary search-result URLs. The Brave cache stores throttle metadata only.
- Native HTTPS requests use fixed provider endpoints, no redirects, public-address checks, response limits and a deadline. Cached online evidence is private, bounded and expires. Online text is treated as untrusted. The terminal emits validated source links, code-owned manual checks and the narrowly supported conditional PEP 668 procedure, without running commands from results or saving them as reviewed repairs.
- Reviewed memory is stored at a user-chosen local path. Use a private directory and sanitize notes before saving or sharing them.
- Legacy model research is explicit and uses pinned artifact digests. The primary release ships without a model.
- Obtain releases from the official GitHub repository and verify every published SHA-256 checksum. The owner has approved unsigned diagnostic release artifacts; a detached publisher signature is optional. Checksums detect corruption or differences from the published manifest, but are not independent publisher authentication. Keep dependency audits, CI, license notices and release provenance mandatory. See the [release handoff](docs/release-completion-handoff.md).

## Disclosure process

After receiving a private report, maintainers will attempt to:

1. reproduce and assess the issue;
2. determine affected versions;
3. prepare a fix and regression coverage;
4. release the fix;
5. coordinate public disclosure when appropriate.

Response times are best effort; TermSense is currently maintained as an open-source project rather than a staffed security service.
