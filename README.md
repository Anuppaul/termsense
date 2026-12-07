# TermSense

TermSense is a native Linux tool for diagnosing terminal command failures. The deterministic core runs offline and uses the program, exit status, and captured error text to identify supported symptoms and suggest manual checks. It requires no neural model, Python runtime, GPU, API key, or daemon. All repairs are manual.

## Install and check

For the Linux amd64 Debian package on Debian or Ubuntu, verify the publisher signature and file checksums before installation. See the [release handoff](docs/release-completion-handoff.md).

```bash
sudo apt install ./termsense_0.2.0-rc.1_amd64.deb
termsense --version
termsense doctor
```

Open a new interactive terminal after installing. Bash with the distribution startup files and Fish activate automatically. The replacement package has Debian revision `0.2.0~rc.1-3`, so APT can upgrade the earlier local candidate. The CLI version remains `0.2.0-rc.1`.

For a portable install, extract `termsense_0.2.0-rc.1_linux_amd64.tar.gz` and run `./termsense-0.2.0-rc.1-linux-amd64/termsense --version`. You can place the executable on your PATH with `install -Dm755 termsense-0.2.0-rc.1-linux-amd64/termsense "$HOME/.local/bin/termsense"`. Keep the extracted `shell/` adapters where you can source them. From a source checkout, `bash scripts/install.sh` installs under `~/.local` by default.

## Diagnose a failure

```bash
termsense run -- cat /dev/termsense-example-absent
printf '%s\n' 'fatal: not a git repository' | termsense analyze git --status 128
printf '%s\n' 'E: Unable to locate package fixture' | termsense diagnose apt --status 100
```

`run` executes the supplied external command and forwards its output and termination status. Diagnosis adds separate text to stderr when evidence supports it. Use `termsense run --passthrough -- PROGRAM ARGS` for interactive programs that need direct terminal access on all descriptors. `analyze` and `diagnose` accept evidence on stdin without running the named program. `termsense --help` and `termsense COMMAND --help` show options.

## Automatic terminal diagnosis

Try these in a new Bash or Fish terminal after installing the Debian package. Use a directory outside a Git repository for the Git example.

```bash
git -C /tmp status
python3 -c "import nonexistent_module_123"
ls /nonexistent_directory_123
```

TermSense appends a model-free explanation and manual check when the captured evidence supports them. The automatic wrappers cover specific Git inspection commands, single-module Python imports, single-operand file utilities and failed absolute-path `cd`. Bash also wraps selected read-only inspection forms for APT, Docker and systemd, and `cargo check` and `cargo build`. Automatic diagnosis uses command output only. It requires separate authorization for any scoped local observation.

Non-login Bash uses the distro's bash-completion startup. If a customized startup skips it, source `/usr/share/termsense/startup.bash` from your interactive Bash configuration. Debian and Ubuntu Zsh lack a package drop-in directory. An administrator can add the guarded system-wide include documented under [compatibility](docs/COMPATIBILITY.md). Portable and source installs can use the matching `terminal-integration.*` adapter and `termsense_auto_start /absolute/path/to/termsense`. The `termsense run --` fallback works without a shell adapter.

Use `command ls /some/path` to bypass a wrapper for one invocation, or `termsense_disable` in the current shell. `TERMSENSE_BYPASS=1` disables automatic capture for a command or a fresh shell launched with that setting. Explicit CLI diagnosis remains available. Editors and other interactive applications can run normally or with explicit `--passthrough`.

## Authorize scoped local inspection

Run this separately when you want a supported read-only metadata observation under an absolute root:

```bash
TERMSENSE_EXPERIMENTAL=1 TERMSENSE_INTERPRET=1 TERMSENSE_CONTEXT_ROOT=/dev \
  termsense run -- lsblk /dev/termsense-example-absent
```

For saved evidence, `termsense interpret PROGRAM --status CODE` reads stdin. Supply original operands with `--arg=VALUE` and use `--context-root DIRECTORY` only when you authorize local inspection. Reports distinguish observed symptoms, current local observations, and unconfirmed hypotheses. The interpreter abstains when it lacks sufficient evidence. Follow the suggested manual verification before acting. [Diagnostic scope and report contract](docs/evidence-analysis.md) · [Controlled evaluation](docs/verification/2026-12-06-accuracy-closure.md)

The frozen controlled reference evaluation identified 68 of 68 known cases and accepted 0 of 63 unknown cases across 25 fixture families and 12 domains. Independent field accuracy remains unmeasured. Legacy neural inference remains available through explicit research interfaces and has not passed independent field validation. Primary packages ship without a model.

## Add live evidence to automatic diagnosis

An eligible failure prints its local explanation first. On the first eligible failure in a foreground interactive terminal, a new installation offers one explicit network-consent decision. Accepting it enables automatic routing for later failures; declining keeps automatic research offline. No provider selection or activation command is required.

Bash command-not-found events use the same consent and research pipeline after the native Ubuntu suggestions, sending only the fixed error category rather than the missing command name or arguments. The automatic router searches public GitHub Issues alongside the more relevant of Stack Overflow and Ask Ubuntu. If the selected Stack Exchange site provides no usable finding, the other site can be tried within the same two-second transport deadline and shared rate-limit budget. The terminal displays research progress, then merges compatible source evidence and withholds disputed recommendations. This is bounded multi-source search. Automatic mode also checks a fixed official-documentation catalog and optionally searches the broader web using Brave Search when `TERMSENSE_BRAVE_API_KEY` is configured. Brave may require a paid plan. Search results are unverified links; TermSense never fetches arbitrary result URLs, executes commands from web pages, or sends captured terminal data. Accepted Stack Exchange answers are fetched within the shared transport deadline and checked against the local symptom. A second fixed query may be attempted if the first search returns no usable finding. Existing version-1 grants must be explicitly renewed with `termsense research-policy auto` (or the original narrower policy command); the expanded scope is not granted silently.

Existing single-provider grants retain their original scope. To explicitly switch them to automatic routing, run `termsense research-policy auto`. Exact-query, session and persistent single-provider grants remain supported. `termsense research-policy revoke` returns to offline mode. Set `TERMSENSE_RESEARCH_OFFLINE=1` to override authorization in a command or shell. No network access occurs without consent.

Only fixed public phrases leave the machine. Captured text, file and repository paths, module names, command arguments, and credentials stay local, except the optional Brave API key used solely to authenticate to Brave. Retrieved links or manual checks appear only when they pass relevance and compatibility checks. A related report can provide a lead while the local diagnosis abstains. Online findings do not establish a cause or execute a repair.

The automatic lookup uses a short deadline and a separate private cache under `${XDG_CACHE_HOME:-$HOME/.cache}/termsense-research-v1`. Cache entries expire. Removing this directory while TermSense is idle clears cached research without affecting reviewed memory. The earlier experimental terminal prompt setting is replaced by `research-policy ask`. The explicit `troubleshoot --approve-query` workflow remains available. [Security and privacy policy](SECURITY.md)

Use `termsense memory-lookup --help` and `termsense memory-record --help` to inspect and maintain reviewed local notes. A recorded failed attempt can withhold that source from future plans for the same issue. `termsense research-assess --help` describes assessment of previously saved research results.

## Uninstall

For a Debian install, run `sudo apt purge termsense`. New shells then start without TermSense. Existing wrappers fall back to native commands when the executable is removed. Remove any startup lines that you or an administrator added if you no longer need them. Package purge preserves user data and reviewed memory. For a portable install, remove the copied executable and the extracted bundle. For a source install, run `bash scripts/uninstall.sh` with the original `--prefix` if customized. The source uninstaller's optional `--purge` removes local TermSense cache, state, and configuration.

## Project references

- [Compatibility and shell behavior](docs/COMPATIBILITY.md)
- [Release process](docs/RELEASE_PROCESS.md) and [changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md) and [MIT license](LICENSE)
- [Historical v0.1.0 autocomplete release](RELEASE_NOTES_v0.1.0.md)
