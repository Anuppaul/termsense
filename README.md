<p align="center">
  <img src="assets/termsense-logo.svg" alt="TermSense logo" width="112" height="112">
</p>

<p align="center">
  <img src="assets/termsense-banner.svg" alt="TermSense — native, offline-first terminal error assistant for Linux" width="100%">
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-147d69?style=flat-square" alt="MIT license"></a>
  <a href="https://github.com/Anuppaul/termsense/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Anuppaul/termsense/ci.yml?branch=main&amp;style=flat-square&amp;label=Diagnostic%20CI" alt="Diagnostic CI status"></a>
  <a href="https://github.com/Anuppaul/termsense/actions/workflows/release.yml"><img src="https://img.shields.io/github/actions/workflow/status/Anuppaul/termsense/release.yml?style=flat-square&amp;label=Release%20workflow" alt="Release workflow status"></a>
  <a href="https://github.com/Anuppaul/termsense/releases"><img src="https://img.shields.io/github/v/release/Anuppaul/termsense?include_prereleases&amp;style=flat-square" alt="Published release version"></a>
  <img src="https://img.shields.io/badge/Rust-native-b65c38?style=flat-square&amp;logo=rust" alt="Native Rust">
  <img src="https://img.shields.io/badge/Linux-amd64-35678b?style=flat-square&amp;logo=linux&amp;logoColor=white" alt="Linux amd64">
</p>

<p align="center">
  <strong>Understand the error. Find the evidence. Choose the fix.</strong>
</p>

<p align="center">
  <a href="#install-and-check">Install</a> ·
  <a href="#quick-examples">Demo</a> ·
  <a href="#what-termsense-does">Features</a> ·
  <a href="#how-it-works">Architecture</a> ·
  <a href="#add-live-evidence-to-automatic-diagnosis">Research &amp; privacy</a> ·
  <a href="#validation-and-limitations">Validation</a> ·
  <a href="#contribute">Contribute</a>
</p>

# TermSense

**A native, offline-first terminal error assistant for Linux.** TermSense explains supported command failures, corrects common syntax mistakes, and can research public documentation when local evidence is insufficient. It is written in Rust. The normal diagnostic core needs no neural model, Python runtime, GPU, API key, or daemon. It never applies a repair automatically.

[MIT license](LICENSE) · [Releases](https://github.com/Anuppaul/termsense/releases) · [Compatibility](docs/COMPATIBILITY.md) · [Security](SECURITY.md) · [Changelog](CHANGELOG.md)

> **Release candidate: 0.2.0-rc.1.** The approved scope is local diagnostics, authorized online research, and a narrowly validated manual Python PEP 668 procedure. Broader evidence-driven repairs and legacy neural interfaces remain experimental. This version does not promise to solve every Linux error. The historical v0.1.0 autocomplete experience is no longer the primary product.

## What TermSense does

| Capability | Behavior |
| --- | --- |
| Command spelling | Finds a supported installed executable matching a typo and checks recognized arguments. |
| Contextual syntax | Suggests a unique, compatible correction for supported rejected flags and subcommands; keeps other arguments intact. |
| Local diagnosis | Explains supported native failures and provides context-specific manual checks. |
| Dynamic command knowledge | Discovers installed Debian-family package identity, versions, and package-owned manuals/completion declarations without executing unknown tools for discovery. |
| Scoped investigation | Performs bounded, read-only observations only with an explicitly authorized root; withholds unsupported repairs. |
| Public research | Searches GitHub Issues, Stack Overflow, Ask Ubuntu and fixed official documentation; optional keyless Mwmbl and configured Brave discovery. |
| Web-backed procedure | Offers the documented, conditional PEP 668 virtual-environment workflow for narrowly supported pip invocations. |
| Cache and privacy | Reuses eligible private, expiring research evidence; respects offline mode and revocation. |
| Installation doctor | Reports the active executable, Debian package and distinct PATH matches; never removes duplicate installations. |
| Shell integration | Supported automatic Bash and Fish capture; configured Zsh; explicit capture for other command shapes. |

## Quick examples

![Illustrative local correction and web-backed PEP 668 terminal output](assets/termsense-diagnostic-demo.svg)

```text
$ gti status
TermSense: Command not found.
  Likely cause: Typographical error.
  Suggested solution:
    git status

$ docker contaner ls
TermSense: docker rejected a subcommand.
  Suggested solution:
    docker container ls

$ python3 --versoin
TermSense: python3 rejected an option.
  Suggested solution:
    python3 --version

$ ls /nonexistent_directory_98765
TermSense: The command could not locate the requested path or one of its parent directories.
  Next: ls -ld -- '/nonexistent_directory_98765'
  Next: ls -la -- '/'
```

These excerpts omit native command output and other evidence lines for readability. Corrections are suggestions, not command execution. A sufficiently supported local syntax correction avoids online research.

### When the shell splits a command name

```console
$ termsense fix -- NVIDIA SMI
  Likely cause: Use a hyphen instead of a space and keep the command lowercase.
  Suggested command: nvidia-smi
  Evidence: an executable with this name is on PATH.
  Verify (manual): command -v -- nvidia-smi
  Suggested solution:
    nvidia-smi
```

This example assumes the NVIDIA utility is installed. If it is absent, TermSense explains how to check the driver utilities. A spelling match cannot establish GPU or driver health. The automatic command-not-found hook and `termsense run -- NVIDIA SMI` preserve exit status 127. The `fix` command inspects a name without running it. Use `termsense fix --json -- NVIDIA SMI` for an offline report.

For documented tools, `termsense fix --search -- NVIDIA SMI` requests public evidence under your current research policy. For an unknown split name, pass only two or three public alphabetic name parts. TermSense asks for approval of the exact query in the foreground, even with automatic research enabled. Approved queries and results use the private research cache. Two distinct matching reports are required for a tentative spelling. Never enter private identifiers into a public search.

### Search for a solution

```bash
termsense search --approve python venv
termsense search --json --approve NVIDIA SMI
termsense research-policy web
termsense run -- python3 -c 'import termsense_missing_example'
```

The first two commands check matching official documentation first. If it establishes a supported answer, search stops; otherwise they send the public words you enter to [Mwmbl](https://developer.mwmbl.org/), GitHub Issues and Stack Exchange, and check relevant documentation. Omit `--approve` to preview the request. Never put a private path, credential or internal identifier in a public query.

The third command enables the keyless web index for eligible failures. The final command deliberately triggers an import error. Check the interpreter, follow the conditional remedy if it applies, and verify the outcome. No suggested command runs automatically.

A result link is a lead. A conditional solution requires a supported topic and matching visible text on its documentation page. An unavailable provider, an empty result set and a cached response have different meanings. Use `termsense search --json --approve python venv` to inspect each provider's status. Use `termsense research-policy revoke` to turn off network research for these paths.

## How it works

![Diagnostic flow: native failure, local evidence, eligible authorized research, manual guidance or abstention](assets/termsense-diagnostic-flow.svg)

```text
Native command failure and original exit status
    -> Local error context and supported syntax checks
    -> Installed knowledge / authorized read-only observations (when applicable)
    -> Privacy-safe public research if eligible and unresolved
    -> Evidence-backed explanation, conditional manual procedure or abstention
```

Native output is preserved; diagnostic text is separate. When evidence conflicts or a safe correction cannot be established, TermSense reports the limitation rather than inventing a fix.

## Verified platforms

| Platform | Verified coverage on the diagnostic candidate |
| --- | --- |
| Debian 12, Ubuntu 24.04 and 26.04 (Linux amd64) | Debian package installation, interactive shell lifecycle and purge |
| Fedora 43 and Arch Linux (Linux amd64) | Portable offline runtime smoke tests |
| Bash and Fish | Supported package-managed startup |
| Zsh | Guarded administrator-configured startup include |
| Other architectures, distributions and shells | Not established by this candidate's verification |

See [compatibility](docs/COMPATIBILITY.md) for command capture limits.

## Install and check

For the Linux amd64 Debian package on Debian or Ubuntu, obtain the matching candidate from [GitHub Releases](https://github.com/Anuppaul/termsense/releases) when published. Download from the official repository and verify all entries in `SHA256SUMS` before installation (`sha256sum -c --strict SHA256SUMS`). Detached publisher signatures are optional, not required for this candidate. Checksums detect changed files but do not independently authenticate a publisher. See the [release handoff](docs/release-completion-handoff.md). Do not treat the historical v0.1.0 assets as the diagnostic candidate.

```bash
sudo apt install ./termsense_0.2.0-rc.1_amd64.deb
termsense --version
termsense doctor
```

Open a new interactive terminal after installing. Bash with the distribution startup files and Fish activate automatically. This branch builds Debian revision `0.2.0~rc.1-17`. The CLI version remains `0.2.0-rc.1`. Reopen the terminal after upgrading. If `termsense doctor` reports a different executable earlier on PATH, inspect and back up the old installation before removing it from PATH. The doctor never deletes a file.

For a portable install, extract `termsense_0.2.0-rc.1_linux_amd64.tar.gz` and run `./termsense-0.2.0-rc.1-linux-amd64/termsense --version`. You can place the executable on your PATH with `install -Dm755 termsense-0.2.0-rc.1-linux-amd64/termsense "$HOME/.local/bin/termsense"`. Keep the extracted `shell/` adapters where you can source them. From a source checkout, `bash scripts/install.sh` installs under `~/.local` by default. Avoid unintentionally shadowing a Debian installation.

To build from source (Rust/Cargo and Git required):

```bash
git clone https://github.com/Anuppaul/termsense.git
cd termsense
cargo build --release --locked
bash scripts/install.sh --skip-build
```

Debian and portable release packaging additionally requires Python 3, Cargo with the locked dependency sources available, and the packaging tools documented in the [release process](docs/RELEASE_PROCESS.md).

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

When a correction needs your input, look for `repair_reasoning.recovery.repair_input_keys`. For example, if the intended search depth is two, repeat the same saved diagnosis with `--repair-input depth=2`. Use only non-secret values. If `repair_input_requires_scope` is true, supply an authorized absolute directory with `--observe-root` for read-only metadata checks. Review any suggested command before running it. [Supported choices and examples](docs/COMPATIBILITY.md#supplying-a-missing-choice)

For explicit public documentation research, export the token from `termsense research-policy webpage-session https://HOST` as `TERMSENSE_RESEARCH_WEBPAGE_SESSION`, then use `termsense command-knowledge PROGRAM --official` or `termsense dynamic-diagnose --official --status CODE -- PROGRAM ARGS` with the captured stderr on stdin. Use the verified documentation origin in the local knowledge report. For Debian 12/13 and Ubuntu 20.04/22.04/24.04/26.04, package-owned section 1 manuals can also be discovered via the respective distribution manual host when separately authorized. Ubuntu manual package identity must match installed ownership. General search extracts bounded visible page prose only under an existing exact-origin grant; distinct compatible source families must agree before a corroborated allowlisted check is displayed. Otherwise links remain unverified leads. Each grant covers only its exact HTTPS origin; pass up to three origins to `webpage-session` to compare distinct sources. Use `termsense search --approve --source HTTPS_URL --source HTTPS_URL PUBLIC_WORDS` to compare explicitly reviewed pages without sending a query to search providers. The usual offline switch and policy revocation also cover these requests. Authorized webpage discovery defaults to a five-second budget, with a separate reserved page budget after provider search. For explicit official-manual retrieval, set `TERMSENSE_WEBPAGE_TIMEOUT_MS` from 250 to 10000 to change its budget; general page comparison remains bounded at five seconds.

## Add live evidence to automatic diagnosis

A fresh install enables local diagnosis and public-source research automatically in supported interactive terminals. An eligible failure prints its local explanation first, then starts the search. Installation and successful commands do not trigger research.

For command-not-found errors, TermSense checks installed executables for nearby spellings and uses recognized arguments to confirm a correction. A sufficiently supported correction is shown without a web lookup. TermSense also checks supported command syntax failures, such as `git stats` and `python3 --versoin`, against the original arguments and native error. It suggests one compatible correction and leaves execution to you. For a recognized missing tool the automatic query includes its documented name. Other unresolved names use a fixed error category after the native shell suggestions. The router searches public GitHub Issues alongside the more relevant of Stack Overflow and Ask Ubuntu. If that Stack Exchange site has no usable finding, the other site can be tried within the same two-second transport deadline. TermSense also checks a fixed official-documentation catalog, displays search progress and merges compatible evidence with the local explanation. Accepted Stack Exchange answers are checked against the local symptom. A second fixed query may be attempted if the first search returns no usable finding.

Existing exact-query, session and persistent single-provider settings retain their scope, and earlier offline decisions stay offline. Settings from older unsupported scopes stay inactive. To explicitly enable extended automatic routing, run `termsense research-policy auto`. To include Mwmbl without an API key, use `termsense research-policy web`. Both extended modes use Brave Search if `TERMSENSE_BRAVE_API_KEY` is configured. Run `termsense research-policy revoke` to turn research off, or set `TERMSENSE_RESEARCH_OFFLINE=1` for a command or shell.

Automatic queries use code-owned public phrases or bounded, corroborated public product names, major/minor versions and allowlisted error codes. Captured text, file and repository paths, module names, command arguments, and credentials stay local, except the optional Brave API key used solely to authenticate to Brave. Retrieved links or manual checks appear only when they pass relevance and compatibility checks. A related report can provide a lead while the local diagnosis abstains. Online findings do not by themselves establish a local root cause, and never execute a repair. Downloaded pages are treated as untrusted evidence.

To diagnose an externally managed Python error on Debian or Ubuntu, use `termsense run -- python3 -m pip install PACKAGE` in an interactive terminal. With a distribution-packaged interpreter, TermSense checks the Python Packaging specification and can display a conditional, manual procedure to create a virtual environment, retry the install, and check its dependencies. Supported targets are a single public package, optionally pinned to one version, or one local wheel with `--no-index --no-deps`. Review the package and prerequisites before copying any command. Complex pip invocations and broader web-derived repairs remain experimental.

The automatic lookup uses a short deadline and a separate private cache under `${XDG_CACHE_HOME:-$HOME/.cache}/termsense-research-v1`. Cache entries expire. To clear only the research cache while TermSense is idle:

```bash
rm -rf -- "${XDG_CACHE_HOME:-$HOME/.cache}/termsense-research-v1"
```

This does not revoke authorization or remove reviewed memory. For offline operation use `TERMSENSE_RESEARCH_OFFLINE=1`. To inspect the policy run `termsense research-policy status`. The earlier experimental terminal prompt setting is replaced by `research-policy ask`. The explicit `troubleshoot --approve-query` workflow remains available. [Security and privacy policy](SECURITY.md)

Use `termsense memory-lookup --help` and `termsense memory-record --help` to inspect and maintain reviewed local notes. A recorded failed attempt can withhold that source from future plans for the same issue. `termsense research-assess --help` describes assessment of previously saved research results.

## Validation and limitations

The security-fixed source merged through [PR #28](https://github.com/Anuppaul/termsense/pull/28) at commit `6478d95`. Its tested development tree passed all 11 [branch CI jobs](https://github.com/Anuppaul/termsense/actions/runs/47824976982) and all 11 [PR CI jobs](https://github.com/Anuppaul/termsense/actions/runs/47825023254). The maintainer's local report records 405 passing Rust tests (four historical tests ignored), 71 passing Python tests, embedded checks, and installed shell lifecycle tests. Runtime and build dependencies use `serde_json 1.0.157` to address RUSTSEC-2026-0649 and RUSTSEC-2026-0650.

On the maintainer's Ubuntu machine, all five tested syntax corrections, PATH diagnostics, absolute-path guidance and cached PEP 668 solution generation worked. A recorded cached PEP 668 run generated its solution in 184.067 ms with three cache hits and no live provider request; this is one local observation, not a general latency guarantee. Live PEP 668 procedures were reported verified on Debian 12 and Ubuntu 26.04.

Broader repair acceptance remains unmet. The last examined 36-case regression replay reported 16/36 correct classifications, 3/36 supported root causes, 7/36 actionable diagnoses and 2/11 verified repairs. Those results are not fresh unseen accuracy estimates. The subsequent Python procedure was a narrow functional validation, not a new held-out benchmark. Independent field accuracy and arbitrary web-derived repair coverage remain unestablished.

Run local verification from a clean source checkout:

```bash
bash scripts/release-readiness.sh
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s benchmarks/diagnosis
cargo audit --deny warnings
```

See [security](SECURITY.md) and [release process](docs/RELEASE_PROCESS.md). All recommendations require operator review, especially package installation and commands with side effects.

## Uninstall

For a Debian install, run `sudo apt purge termsense`. New shells then start without TermSense. Existing wrappers fall back to native commands when the executable is removed. Remove any startup lines that you or an administrator added if you no longer need them. Package purge preserves user data and reviewed memory. For a portable install, remove the copied executable and the extracted bundle. For a source install, run `bash scripts/uninstall.sh` with the original `--prefix` if customized. The source uninstaller's optional `--purge` removes local TermSense cache, state, and configuration.

## Contribute

**Open-source contributors wanted.** Help improve real Linux terminal diagnostics, Rust parsers, shell integration, compatibility, privacy and source-backed guidance. Beginners and experienced developers are welcome; no paid API or model is needed.

[Join the contributor invitation](https://github.com/Anuppaul/termsense/issues/31) · [Good first issues](https://github.com/Anuppaul/termsense/labels/good%20first%20issue) · [Help wanted](https://github.com/Anuppaul/termsense/labels/help%20wanted) · [Contribution guide](CONTRIBUTING.md)

## Project references

TermSense is open source under **MIT** (SPDX: `MIT`). Third-party dependencies retain their own licenses. See the original notices included in the packages. No OpenSSF certification is claimed. Contributions and vulnerability reports are welcome through the documented channels.

- [Compatibility and shell behavior](docs/COMPATIBILITY.md)
- [Release process](docs/RELEASE_PROCESS.md) and [changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md), [code of conduct](CODE_OF_CONDUCT.md), [governance](GOVERNANCE.md), and [support](SUPPORT.md)
- [MIT license](LICENSE) and [third-party notices and redistribution requirements](THIRD_PARTY_NOTICES.md)
- [Diagnostic release candidate notes](RELEASE_NOTES_v0.2.0-rc.1.md)
- [Historical v0.1.0 autocomplete release](RELEASE_NOTES_v0.1.0.md)
