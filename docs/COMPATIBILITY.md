# Diagnostic release candidate compatibility

| Area | Candidate coverage |
| --- | --- |
| Linux amd64 | Native executable and portable archive |
| Debian 12, Ubuntu 24.04 and Ubuntu 26.04 (amd64) | Offline Debian package installation, execution, and purge |
| Fedora 43 and Arch Linux (amd64) | Offline portable runtime smoke tests |
| Bash 5+, Fish 3.x/4.x | Package-managed interactive startup on verified distro configurations |
| Zsh 5.9 | Automatic after a guarded system-wide include |
| Other architectures and distributions | Outside this candidate's verified coverage |

The Debian package declares the executable's minimum glibc version. The portable executable has the same glibc requirement. Normal operation requires no Python, network access, model, or background service. Run `termsense doctor` on the target system for local compatibility information.

## Shell startup

The Debian package owns a Bash login profile hook, a Bash completion compatibility hook, and a Fish vendor configuration file. Default desktop-style interactive Bash and Fish start automatically. Bash configurations that skip the system login profile and bash-completion need their own include of `/usr/share/termsense/startup.bash`.

Stock Debian and Ubuntu Zsh have no vendor startup drop-in. An administrator can add this guarded line to `/etc/zsh/zshrc` once:

```zsh
[[ -r /usr/share/termsense/startup.zsh ]] && source /usr/share/termsense/startup.zsh
```

The package leaves distro and personal startup files alone. The guarded include remains harmless after purge. For portable or source installation, source the appropriate adapter and call `termsense_auto_start /absolute/path/to/termsense` in interactive startup. Use `termsense_disable` to remove this session's integration or `command PROGRAM ARGS` to bypass a wrapper once. Explicit `termsense run -- PROGRAM ARGS` remains available.

## Supported capture

Automatic capture recognizes the Git `status`, `status --short`, and `rev-parse HEAD` forms, including common preceding global options such as `-C`. It captures simple one-module Python imports, selected single-operand filesystem commands, and absolute-path `cd` failures. Bash additionally supports narrow APT, Cargo, Docker and systemd diagnostic forms. Bash, Fish and configured Zsh capture selected syntax errors in Git, Python, GNU ls, Cargo, Docker and systemctl. TermSense requires a supported native parser error and high-confidence argument match for a correction. Ambiguous long options and unknown extensions may be left to native help or web research. Package-manager mutations, arbitrary Python and Node programs, interactive applications, unsupported option shapes, and most shell builtins run natively.

The adapters keep commands native in scripts and bypass capture for pipelines, redirected descriptors, background jobs, and substitutions. Fish external capture runs only for standalone commands typed at the live prompt. An existing alias or function takes precedence. The stock Ubuntu Bash command-not-found handler supplies its normal output and status before TermSense adds its check. Non-stock Bash and existing Zsh handlers are left in charge. Fish composes supported vendor handlers and leaves customized handlers alone. Automatic diagnostics recognize supported error text formats and can abstain for other formats or locales.

Native stdout and stderr are forwarded and the runner preserves command status and signal termination. Diagnostic lines go to stderr. Use `termsense run --passthrough -- PROGRAM ARGS` when an interactive program requires direct access to all terminal descriptors. Incomplete output, unsuitable terminal controls, or ambiguous evidence can withhold a diagnosis. Automatic activation adds no prompt status notices. The legacy manual Bash adapter still offers opt-in pipeline status notices.

See the [README](../README.md) for installation, scoped inspection, and removal. For a compatibility report, include the version, distribution, shell, and a sanitized command and doctor result.

## Dynamic command knowledge

Use `termsense run -- PROGRAM ARGS` for commands outside the automatic shell adapters. On a supported native failure, TermSense can inspect the resolved executable, the distro's installed package database, and package-owned manual and completion files. It uses the package version and documented syntax without launching the executable as a discovery probe. Package discovery currently supports Debian-family metadata. Literal Fish completion declarations can contribute inventory without sourcing a script. Bash and Zsh procedural completion files are listed as local references.

`termsense command-knowledge PROGRAM` prints installed identity, option arity, subcommands, and source paths. `termsense dynamic-diagnose --status CODE -- PROGRAM ARGS` reads stderr on stdin and returns the structured local analysis. It may abstain for unfamiliar parser formats, missing documentation, competing corrections, or unsafe changes. Shell aliases, pipelines, interactive apps, and redirections retain the existing adapter behavior.

### Diagnosis without a package database

A subset of English diagnostics from `cut`, `sort`, `tr`, `grep`, `sed`, `diff`, `find`, `stat`, `tar`, `jq`, `curl` and `patch` can be recognized from the program, exit status and complete stderr alone. For example, both commands below consume the same saved message. Neither runs the failing command.

```bash
printf '%s\n' 'cut: invalid decreasing range' | termsense analyze cut --status 1
printf '%s\n' 'cut: invalid decreasing range' | termsense dynamic-diagnose --status 1 -- cut -b 8-2 data
```

Look for `native_guidance` in the analysis or `context.native_guidance` in the dynamic report. Its `id`, `category`, `symptom` and `check` describe an observed problem and a manual next step. Clients should allow this optional field to be absent. The fallback accepts short ASCII messages with recognized trailers and withholds a match for conflicting output. Package-specific option corrections still require their own evidence.

### Manual corrections and output checks

For simple invocations of system `cut`, `sort`, `tr`, `grep` and `sed`, the native error and original arguments can support a manual edit without a packaged manual. Supported cases include reversed ranges, a single zero position, a zero line address on a standalone print command, repeated separators, an incomplete character set, conflicting literal matchers and a missing substitution delimiter. Review the intended selection or transformation first. Complex scripts, in-place edits, extra options, ambiguous delimiters and unrecognized executables receive no such correction.

Try `termsense run -- cut -b 5-2`. The original command fails. TermSense can suggest `cut -b 2-5` and keeps the original exit status. In `dynamic-diagnose`, `decision.recommend.argv` contains arguments only. The corresponding `manual_action.argv` includes the program. Neither is executed.

Additional corrections use the current local file with explicit `--observe-root` authorization. For a single regular file passed to `stat` with a trailing slash, TermSense can suggest removing the slash. For an XZ stream rejected by an explicit LZMA test, it can suggest testing the same file in XZ mode. The header check cannot establish stream integrity. Neither correction is available from a filename alone.

After reviewing and trying a correction independently, compare a known sample with its output. This example assumes the input was `abcdef` followed by a newline.

```sh
termsense verify-outcome <<'JSON'
{
  "program": "cut",
  "before": {"status": 1, "stderr": "cut: invalid decreasing range", "complete": true},
  "after": {"status": 0, "stderr": "", "complete": true},
  "output_check": {"expected_stdout": "bcde\n", "observed_stdout": "bcde\n"}
}
JSON
```

The optional `output_check` compares supplied UTF-8 strings exactly, including trailing newlines. Each value is limited to 64 KiB. The report includes `output_match` only for a recognized failure followed by a successful exit and complete observations. A mismatch produces `successful_exit_output_mismatch`. Matching output is evidence about that sample only. The command never reruns the program and `repair_verified` remains false.

With an authorized `--observe-root`, an investigation can distinguish an absent final entry, a missing parent, and a path component that is a file. When the checks support a single cause, the repair report can include a more specific diagnostic instruction and a follow-up verification step. These observations describe the current state. TermSense does not create directories, change permissions or rerun the command.

### Recovery when the intended value is unknown

Use `termsense run -- PROGRAM ARGS` for live terminal diagnosis. For a saved failure, supply the original program, arguments, exit status and complete English stderr to `dynamic-diagnose`. This example analyzes a date error without running `date`.

```sh
printf '%s\n' "date: invalid date '2030-15-09'" |
  termsense dynamic-diagnose --status 1 -- date -d 2030-15-09
```

The month is outside the valid range. TermSense asks for the original calendar date and explains how to check the result. It leaves the day and month choice to the operator.

A recognized case can add `repair_reasoning.recovery` to the report.

| Field | Meaning |
| --- | --- |
| `issue` | The matched failure in this invocation |
| `required_input` | What to obtain or confirm before acting |
| `instruction` | The next step and any relevant alternatives |
| `verification` | An independent observation to check after a reviewed change |

A plan can accompany an abstention. Only `decision.recommend.argv` and a matching `manual_action.argv` describe an explicit invocation correction. Never execute text from a report automatically. Keep `context.category` for broad routing. The more specific `repair_reasoning.category` may distinguish `invalid_format`, `missing_file` and `missing_directory`.

| Situation | Recovery behavior |
| --- | --- |
| Delimited fields, translation, match groups, quit commands and diff output | Check the original modes and operands. Offer a limited edit only for a recognized argument shape. |
| AWK expressions, find predicates, stat formats, jq values and Make targets | Identify the missing field, argument, binding or definition. The requested operation determines the value. |
| Compiler dialect and date precision | Preserve strict syntax-only checks or use a precision advertised by the failing program when applicable. |
| Archive checks and file paths | With `--observe-root`, test for a single compatible sibling or a readable file candidate. The operator must confirm its identity. A sibling cannot restore lost data. |
| Extraction, copy, links and patching | Retain overwrite protection. Review the destination, patch and target before any write. |
| Certificate, manifest and endpoint failures | Obtain trust material and service addresses from their configured sources. TermSense does not select a trust anchor or probe hosts. |

Scoped checks use relative operands within the authorized root and reject symlink traversal. Archive checks inspect bounded headers without extracting content. For two compressed siblings smaller than 512 bytes, the longer stream may be offered for an integrity test only when it starts with every byte of the shorter stream. A shared extension, similar name or identical header alone is insufficient. Single-member suggestions for ZIP are limited to a small, simple directory layout. Info-ZIP status 9 can accompany empty stderr, so the report leaves the cause open unless a local observation distinguishes a missing file from an invalid archive. The original exit status and standard output remain unchanged.

### Supplying a missing choice

When a diagnosis depends on your intent, check `repair_reasoning.recovery.repair_input_keys`. For a supported failure, repeat the saved diagnosis with one `--repair-input KEY=VALUE` per listed key. Keep the original command, status and stderr unchanged.

```sh
printf '%s\n' "date: invalid date '2030-15-09'" |
  termsense dynamic-diagnose --status 1 --repair-input date=2030-09-15 -- date -d 2030-15-09
```

In this example the operator confirmed September 15. The report marks `operator_supplied` as true and proposes `date -d 2030-09-15` for manual review. Omitting the choice leaves the date unresolved. The command does not run. An unsupported key, a duplicate, a missing field or a value that fails validation returns an error. These fields are offline only and cannot be combined with `--official`.

| Recognized situation | Input | Constraints |
| --- | --- | --- |
| Invalid find depth or type | `depth=2` or `type=f` | Nonnegative decimal depth or one of `b c d f l p s` |
| Invalid diff context | `context=3` | Nonnegative number of lines |
| Empty tr replacement | `replacement=XY` | Same length as the simple source set |
| Missing stat format and path | `field=size` and `file=records.csv` | Choose size, name, mode or type. Supply both keys separately. |
| Invalid calendar date | `date=2028-02-29` | Valid YYYY-MM-DD including leap-year checks |
| Unmatched TAR or ZIP member | `member=docs/notes.txt` | Read-only listing or test, with no automatic member choice already present |
| XZ decoder ceiling | `memory-mib=32` | Higher than the original MiB limit and at least the reported requirement. Check available memory before use. |
| Unbound jq string variable | `string=demo` | Single variable filter and a public value consisting of letters, digits or underscores |
| Unreadable X.509 input | `certificate=public.pem` | This parses a public certificate without changing the trust store. |

| AWK negative index or undefined numeric call | `field=2` or `builtin=sqrt` | Simple BEGIN programs with a variable index or a single unsigned integer literal. Allowed built-ins are int, sqrt, sin, cos and length. |
| Existing gzip or bzip2 output | `stream=stdout` | Supply a binary-safe consumer yourself. No force option or shell redirection is added. |
| Unknown Make target | `reviewed-target=docs` | Review the project first. Make can run arbitrary recipes. |
| curl listener or HTTP 404 | `port=8080` or `route=/docs` | HTTP(S) DNS host or IPv4 loopback with optional explicit port and restricted GET flags. Retain the host, scheme and request flags. No probing, credentials, query, redirect or output options. |
| Occupied unzip destination | `new-directory=extracted` | Requires scope. Use a new directory with no overwrite. Inspect archive paths first. |
| Malformed dd block size | `bytes=4096` and `new-output=copy` | Requires scope. Use 1 to 16777216 bytes and a separate unused destination. Add exclusive creation. |
| Existing exclusive dd output or link destination | `new-output=copy` or `new-link=alias` | Requires scope. Keep exclusive creation or use ln -T without replacement. |
| Unreadable CA bundle | `approved-ca=roots.pem` | Requires scope. Select an independently approved file distinct from the leaf. Never bypass chain verification. |
| Invalid strict SHA-256 manifest | `trusted-manifest=checksums` | Requires scope. Authenticate the replacement and review all paths independently. Keep strict verification. |
| Missing or malformed patch | `reviewed-patch=change.diff` | Requires scope. Review the patch yourself. Only a dry run can be proposed. |

If `repair_input_requires_scope` is true, run the diagnosis from the original directory and pass `--observe-root` with an absolute directory you authorize. TermSense checks path metadata without following symlinks. It requires readable regular inputs with one hard link and, for new destinations, an unused name in a writable directory. These checks are a snapshot. Recheck before running any suggestion. Metadata does not establish trust or authenticate contents.

Each value is limited to 128 ASCII bytes. Supply simple relative paths with no hidden or traversal components. Never put secrets in a field. They appear in command history and can be included in the report. Supplied paths are choices for review and do not grant permission to read files.

### File and build diagnostics

Dynamic reports distinguish source files, output parents, missing build prerequisites and malformed inputs. For example, a missing file listed inside a checksum manifest requires restoring the payload. A mismatched checksum requires an independent integrity check. Perl status 255 is recognized only for supported syntax and version diagnostics. A generic application exception or failed Make recipe gets checks without a guessed fix. A failed batch patch dry run can leave stderr empty. In that case TermSense needs scoped metadata for the original file and patch before it can narrow the failure. Inspect standard output for exact hunk details.

With an explicit observation root, a failed `tar -tf` member listing can identify the sole regular member of a complete uncompressed USTAR file smaller than 16 KiB. Inspection reads a bounded copy and checks the header checksum, size, member type and end markers. Only timestamp metadata is allowed in an optional PAX header. No member content is emitted or extracted. Multiple entries, path overrides, unsafe names, unsupported layouts and incomplete input do not produce an inferred member name.

### Output conflicts

The original failure remains a `resource_conflict` in the context and observed failure. If scoped metadata confirms separate regular input and output files for a supported non-overwriting compression, exclusive copy or hard-link operation, the repair plan identifies the incompatible destination as `invalid_input`. The `occupied_output` field names the file to preserve. Without that evidence, the report keeps the conflict unresolved. A file may have changed since the command failed.

## Executable name recovery

Debian revision `0.2.0~rc.1-14` adds `termsense fix [--json | --search] -- NAME [PART ...]`. The normal and JSON modes work offline. A successful inspection can yield no candidate. Check the JSON `candidate` field and `reason`. The `installed` field means an executable file was found on PATH, without testing its dependencies. The command is never executed by inspection.

- Resolve up to four leading parts with a space replaced by a hyphen, underscore, dot or no separator. Check lowercase variants against up to 64 PATH directories. A matching first executable or competing spellings suppresses a speculative join.
- The built-in documentation catalog covers nvidia-smi, systemctl, journalctl, kubectl and lspci even when absent. Generic PATH matching works for other installed programs. Only recognized arguments can appear in a suggested invocation. Review any omitted arguments separately.
- The automatic shell hook requires a native lookup failure. The explicit run path checks for a missing bare executable. A file with a missing interpreter is a distinct error. Saved diagnostic input requires exit 127 and an exact supported single-line missing-command message.
- Only manual `fix --search` accepts an uncatalogued public query. Use two or three ASCII alphabetic words of 2–16 letters each, with no flags or paths. An interactive prompt previews the hyphenated form and the selected provider. The default is Ask Ubuntu. Offline mode, revocation, cancellation and a declined prompt block this lookup. A single spelling must occur in both title and content on at least two distinct provider records. Different links to one question count once. This is a lead for local verification. It does not establish installation, package identity or trust.

## Keyless web search and conditional solutions

Revision 15 adds `termsense search [--json] --approve PUBLIC WORDS`. The manual route accepts at most 160 bytes, 20 words and 36 bytes per word. Only public search terms belong here. The input filter blocks common option, path and shell syntax. It cannot recognize every secret. None of the contacts below receives captured stderr.

| Setting | Public contacts added for eligible automatic failures |
| --- | --- |
| Fresh defaults | GitHub Issues, Stack Exchange, matching documentation |
| `research-policy auto` | Configured Brave Search in addition to the defaults |
| `research-policy web` | Mwmbl in addition to the auto mode providers |
| Single-provider or session grant | Only the selected provider. Multi-provider manual search is blocked |
| Revoked or offline | No automatic lookup or manual multi-provider search |

The explicitly approved manual query goes to Mwmbl, GitHub Issues, Stack Overflow and Ask Ubuntu under a shared six-second transport deadline. The keyless index is independent of the Brave key. Automatic lookups have a two-second transport budget. Only code-owned terms may be shortened for automatic retries. Exact manual queries are never rewritten. A private cache stores eligible URLs or normalized public evidence, exact approved queries and retry metadata. Cached evidence expires after 24 hours. Revocation blocks retrieval but does not erase previous cache files.

The index ranks title and content coverage, prefers known documentation domains and deduplicates HTTPS links. Arbitrary search result pages need an independent exact-origin grant. Raw snippets cannot supply a command. Linked accepted answers may contribute a restricted read-only manual check. Topic-specific checks, conditional remedies and outcome verification are maintained in Rust and require matching reference content. Covered topics include Python imports, unavailable APT packages, Docker endpoints, capacity, paths, permissions, read-only mounts, DNS, refused connections, port conflicts, missing systemd units and Node module resolution. A matching document does not prove the condition on the local host.

Run the hosted smoke suite locally after a release build with `TERMSENSE_LIVE_TESTS=1 python3 -m unittest discover -s benchmarks/diagnosis -p test_live_research.py -v`. These tests send fixed public phrases with fresh temporary profiles. They do not access user history. Network availability and provider quotas can change. Inspect skipped tests separately.

For native find depth or diff context errors, an unambiguous English cardinal (zero through ninety-nine, including hyphenated tens) can be converted to decimal without a choice. Ambiguous words such as few still require operator input. A successful guided repair is not equivalent to identifying the operator’s original intent without input.
