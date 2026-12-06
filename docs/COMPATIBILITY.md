# Diagnostic release candidate compatibility

| Area | Candidate coverage |
| --- | --- |
| Linux amd64 | Native executable and portable archive |
| Debian 12 and Ubuntu 24.04 (amd64) | Offline Debian package installation, execution, and purge |
| Fedora 43 and Arch Linux (amd64) | Offline portable runtime smoke tests |
| Bash 5+, Zsh, Fish | Opt-in adapters with explicit external-command capture |
| Other architectures and distributions | Outside this candidate's verified coverage |

The Debian package declares the executable's minimum glibc version. The portable executable has the same glibc requirement. Normal operation requires no Python, network access, model, or background service. Run `termsense doctor` on the target system for local compatibility information.

## Shell behavior

Source the matching adapter and run `termsense_enable /absolute/path/to/termsense`. Run an external command with `termsense_run PROGRAM ARGS`, and use `termsense_disable` to disable integration. Zsh offers opt-in `termsense_watch_missing` while preserving an existing command-not-found handler. Bash also offers opt-in watchers for common file utilities and some failed directory changes.

Native stdout and stderr are forwarded and the runner preserves command status and signal termination. Diagnostic lines go to stderr. Use `termsense run --passthrough -- PROGRAM ARGS` when an interactive program requires direct access to all terminal descriptors. Incomplete output, unsuitable terminal controls, or ambiguous evidence can withhold a diagnosis. Bash pipeline notices are opt-in with `TERMSENSE_PIPELINE_NOTICE=always` and have stage status without stderr evidence.

See the [README](../README.md) for installation, scoped inspection, and removal. For a compatibility report, include the version, distribution, shell, and a sanitized command and doctor result.
