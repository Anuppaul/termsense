# Automatic multi-source research

The default local diagnostic engine is unchanged. On the first eligible failed command in a foreground interactive terminal, TermSense offers an explicit choice: permit fixed public error-category queries to GitHub Issues, Stack Overflow and Ask Ubuntu, or remain offline. A refusal persists; revocation is not treated as a new installation. Prior single-provider authorizations remain scoped.

With automatic authorization, GitHub and the preferred Stack Exchange site run concurrently. Operating-system and package errors prefer Ask Ubuntu; developer errors prefer Stack Overflow. The alternate Stack Exchange site is attempted only if the first yields no usable finding and the common deadline permits. Both sites share the same cache/rate-limit bucket. All outgoing phrases originate in the existing fixed query catalog. No raw diagnostic, private operand or arbitrary source URL enters an outbound request.

The progress indicator runs in the foreground; dumb terminals use a plain progress message. It is cleared before final findings. Ctrl+C suppresses late findings, and bounded workers are joined before the original exit status is returned. DNS/transport and scheduler behavior can still affect actual wall time.

Provider assessments are merged conservatively. A conflicting finding withholds recommendations rather than being outvoted by repeated sources. Corroborating links are deduplicated; multiple links do not prove independence or a confirmed cause.

This implementation does not implement unrestricted general-web discovery, GitHub Discussions or official-documentation search. These require separately verified access mechanisms and explicitly authorized destinations. The existing explicit provider CLI remains compatible.

Verification: run standard release-readiness, embedded tests, Python tooling and installed PTY lifecycle tests. CI must pass before replacing the staged rc.1 artifacts. Perform explicitly authorized live checks for all routes and measure cache, cancellation, offline fallback and performance before publication.
