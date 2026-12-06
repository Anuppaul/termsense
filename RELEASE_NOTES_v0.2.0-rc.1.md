# TermSense v0.2.0-rc.1

The first diagnostic release candidate ships an offline deterministic core and opt-in terminal integration for Bash, Zsh, and Fish. Run `termsense doctor` to check compatibility. Use `termsense run -- PROGRAM ARGS` to capture a command and `termsense run --passthrough -- PROGRAM ARGS` for interactive terminal access.

Set `TERMSENSE_EXPERIMENTAL=1 TERMSENSE_INTERPRET=1` for model-free structured diagnosis. Supply `TERMSENSE_CONTEXT_ROOT` only when you authorize bounded metadata inspection under that absolute path. The interpreter can abstain, presents possible causes as unconfirmed, and suggests manual verification. Repairs are always manual. Optional network research requires approval of the exact query.

The frozen controlled evaluation classified 68/68 known cases and accepted 0/63 unknown cases across 12 domains and 25 fixture families. It recorded zero unsupported cause confirmations, automatic repairs, or production overrides. Matched half-CPU runs met the 5 ms P95 gate in all eight repeats. These results cover the recorded evaluation and benchmark workloads. Independent field accuracy remains unmeasured, with 349 pending observations and zero human approvals. Legacy neural interfaces remain research-only.

Linux amd64 artifacts include the standalone executable, Debian package, and portable archive. Offline portable smoke coverage includes Debian 12, Ubuntu 24.04, Fedora 43, and Arch Linux. Package install and purge coverage includes Debian 12 and Ubuntu 24.04. Consult the [install and removal guide](https://github.com/Anuppaul/termsense/blob/v0.2.0-rc.1/README.md) and authenticate the signed manifest before installing.
