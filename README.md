# TermSense

TermSense is a native Linux tool for diagnosing terminal command failures. The deterministic core runs offline and uses the program, exit status, and captured error text to identify supported symptoms and suggest manual checks. It requires no neural model, Python runtime, GPU, API key, or daemon. All repairs are manual.

## Install and check

For the Linux amd64 Debian package, verify the publisher signature and file checksums before installation. See the [release handoff](docs/release-completion-handoff.md).

```bash
sudo apt install ./termsense_0.2.0-rc.1_amd64.deb
termsense --version
termsense doctor
```

For a portable install, extract `termsense_0.2.0-rc.1_linux_amd64.tar.gz` and run `./termsense-0.2.0-rc.1-linux-amd64/termsense --version`. You can place the executable on your PATH with `install -Dm755 termsense-0.2.0-rc.1-linux-amd64/termsense "$HOME/.local/bin/termsense"`. Keep the extracted `shell/` adapters where you can source them. From a source checkout, `bash scripts/install.sh` installs under `~/.local` by default.

## Diagnose a failure

```bash
termsense run -- cat /dev/termsense-example-absent
printf '%s\n' 'fatal: not a git repository' | termsense analyze git --status 128
printf '%s\n' 'E: Unable to locate package fixture' | termsense diagnose apt --status 100
```

`run` executes the supplied external command and forwards its output and termination status. Diagnosis adds separate text to stderr when evidence supports it. Use `termsense run --passthrough -- PROGRAM ARGS` for interactive programs that need direct terminal access on all descriptors. `analyze` and `diagnose` accept evidence on stdin without running the named program. `termsense --help` and `termsense COMMAND --help` show options.

## Enable shell integration

In Bash, source `/usr/share/termsense/terminal-integration.bash`. In Zsh or Fish, source `/usr/share/termsense/terminal-integration.zsh` or `/usr/share/termsense/terminal-integration.fish`, respectively. For the portable bundle, source the matching file under its `shell/` directory. Then run `termsense_enable /usr/bin/termsense` using the absolute path of your installed executable.

```bash
source /usr/share/termsense/terminal-integration.bash
termsense_enable /usr/bin/termsense
termsense_run cat /dev/termsense-example-absent
```

All three shells support `termsense_run` for explicit capture. Bash also offers opt-in watchers such as `termsense_watch_files` for selected file utilities. Run `termsense_disable` in the current shell to disable the integration. If you added startup lines, remove them to disable it in future sessions.

## Opt into model-free contextual diagnosis

Run the structured interpreter for one command with both opt-in switches. Add `TERMSENSE_CONTEXT_ROOT` to authorize bounded, read-only inspection under an absolute root for supported arguments. Keep the root as narrow as practical. Omitting it leaves the structured interpreter in text-only mode.

```bash
TERMSENSE_EXPERIMENTAL=1 TERMSENSE_INTERPRET=1 TERMSENSE_CONTEXT_ROOT=/dev \
  termsense run -- lsblk /dev/termsense-example-absent
```

For saved evidence, `termsense interpret PROGRAM --status CODE` reads stdin. Supply original operands with `--arg=VALUE` and use `--context-root DIRECTORY` only when you authorize local inspection. Reports distinguish observed symptoms, current local observations, and unconfirmed hypotheses. The interpreter abstains when it lacks sufficient evidence. Follow the suggested manual verification before acting. [Diagnostic scope and report contract](docs/evidence-analysis.md) · [Controlled evaluation](docs/verification/2026-12-06-accuracy-closure.md)

Controlled evaluation at the frozen baseline identified 68 of 68 known cases and accepted 0 of 63 unknown cases across 25 fixture families and 12 domains. Independent field accuracy remains unmeasured. Legacy neural inference remains available through explicit research interfaces and has not passed independent field validation. Primary packages ship without a model.

## Privacy and network research

Command diagnosis runs locally. Optional `troubleshoot` research previews a fixed public query. Review it, then pass that exact text with `--approve-query` to authorize transmission. Use `--local` to keep troubleshooting offline. Reviewed solution memory is optional and stored locally at the path you specify. [Security and privacy policy](SECURITY.md)

Use `termsense memory-lookup --help` and `termsense memory-record --help` to inspect and maintain reviewed local notes. A recorded failed attempt can withhold that source from future plans for the same issue. `termsense research-assess --help` describes assessment of previously saved research results.

## Uninstall

Disable the shell integration and remove any startup lines you added. For a Debian install, run `sudo apt purge termsense`. For a portable install, remove the copied executable and the extracted bundle. For a source install, run `bash scripts/uninstall.sh` with the original `--prefix` if customized. The source uninstaller's optional `--purge` removes local TermSense cache, state, and configuration.

## Project references

- [Compatibility and shell behavior](docs/COMPATIBILITY.md)
- [Release process](docs/RELEASE_PROCESS.md) and [changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md) and [MIT license](LICENSE)
- [Historical v0.1.0 autocomplete release](RELEASE_NOTES_v0.1.0.md)
