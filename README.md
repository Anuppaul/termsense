# TermSense

TermSense is a native Linux tool for diagnosing terminal command failures. The deterministic core runs offline and uses the program, exit status, and captured error text to identify supported symptoms and suggest manual checks. It requires no neural model, Python runtime, GPU, API key, or daemon. All repairs are manual.

## Install and check

For the Linux amd64 Debian package on Debian or Ubuntu, verify the publisher signature and file checksums before installation. See the [release handoff](docs/release-completion-handoff.md).

```bash
sudo apt install ./termsense_0.2.0-rc.1_amd64.deb
termsense --version
termsense doctor
```

Open a new interactive terminal after installing. Bash with the distribution startup files and Fish activate automatically. The replacement package has Debian revision `0.2.0~rc.1-12`, so APT can upgrade the earlier local candidate. The CLI version remains `0.2.0-rc.1`.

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

## Investigate unfamiliar commands

Use `termsense run -- PROGRAM ARGS` to capture a command outside the shell adapters. TermSense can discover Debian package identity, installed version, and documented options and subcommands from local package files. Inspect those sources with `termsense command-knowledge PROGRAM`.

For a failed input path, `termsense run --observe-root /absolute/project -- PROGRAM ARGS` authorizes read-only checks within that directory. TermSense may identify a uniquely plausible existing input and describe how to select it manually. It reports when the native failure or observation does not establish a repair. `dynamic-diagnose --observe-root /absolute/project` adds the same structured reasoning to supplied stderr. Neither entry point applies a repair.

The structured report includes an `investigation` graph when a deeper diagnosis is needed and a `manual_action` when the evidence supports one. Local checks stop when the observation budget or deadline is reached. Network and service checks outside the filesystem grant are listed for manual verification.

For explicit public documentation research, export the token from `termsense research-policy webpage-session https://HOST` as `TERMSENSE_RESEARCH_WEBPAGE_SESSION`, then use `termsense command-knowledge PROGRAM --official` or `termsense dynamic-diagnose --official --status CODE -- PROGRAM ARGS` with the captured stderr on stdin. Use the verified documentation origin in the local knowledge report. The grant covers only that HTTPS origin. The usual offline switch and policy revocation also cover these requests. Official discovery defaults to a two-second budget. Set `TERMSENSE_WEBPAGE_TIMEOUT_MS` from 250 to 5000 to change that budget.

## Add live evidence to automatic diagnosis

A fresh install enables local diagnosis and public-source research automatically in supported interactive terminals. An eligible failure prints its local explanation first, then starts the search. Installation and successful commands do not trigger research.

For command-not-found errors, TermSense checks installed executables for nearby spellings and uses recognized arguments to confirm a correction. A sufficiently supported correction is shown without a web lookup. TermSense also checks supported command syntax failures, such as `git stats` and `python3 --versoin`, against the original arguments and native error. It suggests one compatible correction and leaves execution to you. If local evidence is insufficient, research uses a fixed error category after the native shell suggestions. The router searches public GitHub Issues alongside the more relevant of Stack Overflow and Ask Ubuntu. If that Stack Exchange site has no usable finding, the other site can be tried within the same two-second transport deadline. TermSense also checks a fixed official-documentation catalog, displays search progress and merges compatible evidence with the local explanation. Accepted Stack Exchange answers are checked against the local symptom. A second fixed query may be attempted if the first search returns no usable finding.

Existing exact-query, session and persistent single-provider settings retain their scope, and earlier offline decisions stay offline. Settings from older unsupported scopes stay inactive. To explicitly enable extended automatic routing, run `termsense research-policy auto`. Extended mode also uses Brave Search if `TERMSENSE_BRAVE_API_KEY` is configured. Run `termsense research-policy revoke` to turn research off, or set `TERMSENSE_RESEARCH_OFFLINE=1` for a command or shell.

Only fixed public phrases leave the machine. Captured text, file and repository paths, module names, command arguments, and credentials stay local, except the optional Brave API key used solely to authenticate to Brave. Retrieved links or manual checks appear only when they pass relevance and compatibility checks. A related report can provide a lead while the local diagnosis abstains. Online findings do not establish a cause or execute a repair.

To diagnose an externally managed Python error on Debian or Ubuntu, use `termsense run -- python3 -m pip install PACKAGE` in an interactive terminal. With a distribution-packaged interpreter, TermSense checks the Python Packaging specification and can display a conditional, manual procedure to create a virtual environment, retry the install, and check its dependencies. Supported targets are a single public package, optionally pinned to one version, or one local wheel with `--no-index --no-deps`. Review the package and prerequisites before copying any command. Complex pip invocations and broader web-derived repairs remain experimental.

The automatic lookup uses a short deadline and a separate private cache under `${XDG_CACHE_HOME:-$HOME/.cache}/termsense-research-v1`. Cache entries expire. Removing this directory while TermSense is idle clears cached research without affecting reviewed memory. The earlier experimental terminal prompt setting is replaced by `research-policy ask`. The explicit `troubleshoot --approve-query` workflow remains available. [Security and privacy policy](SECURITY.md)

Use `termsense memory-lookup --help` and `termsense memory-record --help` to inspect and maintain reviewed local notes. A recorded failed attempt can withhold that source from future plans for the same issue. `termsense research-assess --help` describes assessment of previously saved research results.

## Uninstall

For a Debian install, run `sudo apt purge termsense`. New shells then start without TermSense. Existing wrappers fall back to native commands when the executable is removed. Remove any startup lines that you or an administrator added if you no longer need them. Package purge preserves user data and reviewed memory. For a portable install, remove the copied executable and the extracted bundle. For a source install, run `bash scripts/uninstall.sh` with the original `--prefix` if customized. The source uninstaller's optional `--purge` removes local TermSense cache, state, and configuration.

## Project references

- [Compatibility and shell behavior](docs/COMPATIBILITY.md)
- [Release process](docs/RELEASE_PROCESS.md) and [changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md) and [MIT license](LICENSE)
- [Historical v0.1.0 autocomplete release](RELEASE_NOTES_v0.1.0.md)
