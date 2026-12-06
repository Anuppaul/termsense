"""Fresh execution families for the accuracy closure holdout."""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import socket
from threading import Thread

from controlled_context_fixtures import fixture as context_fixture, scripts as context_scripts
from controlled_context_fixtures import offline_package_index
from controlled_fixtures import UNKNOWN, make_git_repo, require, setup, write

observe_case = None


def fixture(name, domain):
    return context_fixture("accuracy-" + name, domain)


def scripts(name, domain, program, cases, setup_files=None):
    yield from context_scripts("accuracy-" + name, domain, program, cases, setup_files)


def observable(function):
    def execute():
        for row in function():
            if observe_case is not None:
                observe_case(row)
            yield row
    return execute


def shell():
    yield from scripts("bash-compound-grammar", "shell", "bash", (
        ("wrong-if-terminator", "shell.syntax_error", 'if :; then printf "%s" value; esac',
         "An if compound ends with a case terminator"),
        ("case-in-missing", "shell.syntax_error", 'case item\n    *) : ;;\nesac',
         "The case list lacks the in keyword before its first pattern"),
        ("unexpected-parameter-list", "shell.syntax_error", 'group() { printf "%s" item; )',
         "The compound function body closes with an unmatched parenthesis"),
        ("dangling-assignment-context", "shell.syntax_error", 'while true\n do :\n fi',
         "The loop test is followed by a different compound terminator"),
        ("incomplete-command-pipeline", "shell.syntax_error", 'printf "%s" item |\n)',
         "A pipeline is followed by a closing parenthesis without the next command"),
    ))
    yield from scripts("bash-builtin-parser", "shell", "bash", (
        ("read-invalid-option", "shell.argument_error", 'read -Q received',
         "The Bash read builtin has no -Q flag"),
        ("mapfile-invalid-option", "shell.argument_error", 'mapfile -Z entries',
         "The Bash array reader has no -Z flag"),
        ("read-missing-character-count", "shell.argument_error", 'read -N',
         "The Bash read -N option requires a character count"),
        ("mapfile-missing-origin", "shell.argument_error", 'mapfile -O',
         "The Bash mapfile -O option requires the destination array index"),
        ("printf-missing-variable", "shell.argument_error", 'printf -v',
         "The Bash printf -v option requires a variable name"),
        ("invalid-indirect-local-identifier", "shell.expansion_error",
         'declare -a choices=("in-valid"); echo "${!choices[0]}"',
         "The array element expands to an invalid variable name"),
        ("readonly-assignment", UNKNOWN, 'readonly chosen=have; chosen=change',
         "The Bash builtin marked the existing variable read-only"),
        ("unsupported-local-usage", UNKNOWN, 'local new_value=5',
         "The local binding builtin is used outside a function"),
        ("ambiguous-diagnostics", UNKNOWN,
         'read -Q received\nset -u\nprintf "%s" "$unbound_inside_this_script"',
         "Both an invalid builtin option and an unbound expansion occur in one invocation"),
        ("fd-duplicate-contract", UNKNOWN, 'exec 5<&72',
         "The current Bash process has no fixture descriptor 72"),
        ("directory-stack-underflow", UNKNOWN, 'dirs +50',
         "The fresh process has fewer stack entries than the requested index"),
        ("bad-shell-wait-scope", UNKNOWN, 'wait %99',
         "No job in the noninteractive shell owns the supplied job specification"),
    ))


def storage():
    folder, run = fixture("block-inventory-option-shapes", "storage")
    (folder / "assets").mkdir()
    (folder / "soft").mkdir()
    target_cases = (
        ("separate-short-value", ["-o", "NAME"], "card-a", "absent-resource-a"),
        ("attached-short-value", ["-oNAME"], "card-b", "absent-resource-b"),
        ("separate-long-value", ["--output", "NAME,TYPE"], "card-c", "assets/absent-resource-c"),
        ("equals-long-value", ["--output=NAME,TYPE"], "card-d", "assets/absent-resource-d"),
        ("combined-boolean-flags", ["-nl"], "card-e", "soft/absent-reader-e"),
        ("combined-with-attached-value", ["-noNAME"], "card-f", "soft/absent-reader-f"),
        ("combined-with-separate-value", ["-no", "NAME"], "card-g", "absent-resource-g"),
    )
    for index, (case, flags, operand, destination) in enumerate(target_cases):
        path = folder / operand
        if index % 2 == 0:
            path.symlink_to(destination)
        else:
            intermediary = folder / ("record-" + operand)
            intermediary.symlink_to(destination)
            path.symlink_to(intermediary.name)
        checked = require(path.is_symlink() and not path.exists(),
                          "Checked that the selected link chain terminates inside the fixture at an absent node")
        args = [*flags, "--", str(path)] if index % 2 else [*flags, str(path)]
        yield run(case, "storage.device_missing", "lsblk", args, [checked],
                  "A genuine block inventory failure names a missing authorized target.",
                  context_root=folder)

    folder, run = fixture("block-inventory-ambiguous-and-escape", "storage")
    data = write(folder / "document", "Ordinary file content.\n")
    (folder / "pointer").symlink_to(data.name)
    (folder / "cycle-one").symlink_to("cycle-two")
    (folder / "cycle-two").symlink_to("cycle-one")
    (folder / "away").symlink_to("/tmp/closure-outside-scope")
    (folder / "magic").symlink_to("/proc/self/fd/0")
    for case, paths, why in (
        ("readable-non-block-target", ["pointer"], "A contained link resolves to a known regular file"),
        ("link-loop", ["cycle-one"], "Two fixture symlinks resolve back to one another"),
        ("must-not-follow-outside", ["away"], "The link destination is outside the authorized fixture root"),
        ("must-not-follow-magic", ["magic"], "The link requests procfs file-descriptor indirection outside the root"),
        ("multiple-mixed-inputs", ["pointer", "not-created"], "One operand exists as a regular file while another is absent"),
    ):
        yield run(case, UNKNOWN, "lsblk", ["-o", "NAME", "--", *(str(folder / path) for path in paths)],
                  [why], why, context_root=folder)
    for case, args, why in (
        ("invalid-column-vs-path", ["-o", "UNKNOWN_FIELD", str(folder / "pointer")],
         "The invalid value is an output-column argument rather than a device operand"),
        ("unknown-flag-vs-path", ["--invented-option", str(folder / "missing")],
         "The tool stops at an unrecognized option before resolving the operand"),
    ):
        yield run(case, UNKNOWN, "lsblk", args, [why], why, context_root=folder)


def systemd():
    folder, run = fixture("systemd-valid-unit-name-lookup", "systemd")
    owners = folder / "etc/systemd/system"
    owners.mkdir(parents=True)
    (owners / "task-run.path").symlink_to("target-absent.path")
    (owners / "service-log.service").symlink_to("alias-second.service")
    (owners / "alias-second.service").symlink_to("actual-absent.service")
    for case, verb, unit, why in (
        ("missing-predicate-unit", "is-enabled", "idle-check.path", "No unit path is present for the checked predicate"),
        ("missing-instance-template", "enable", "extract@subdir.service", "Neither instance nor template exists"),
        ("missing-device-unit", "enable", "inbox.mount", "No unit definition exists in the isolated root"),
        ("one-hop-trigger-link", "enable", "task-run.path", "The named path-unit alias points at an absent definition"),
        ("two-hop-consumer-link", "enable", "service-log.service", "The named unit's contained alias chain is absent"),
    ):
        checked = require(not (owners / unit).exists(), "The fixture confirms that the requested unit is unresolved")
        yield run(case, "systemd.unit_missing", "systemctl", [f"--root={folder}", verb, unit],
                  [checked, why], why, context_root=folder)

    folder, run = fixture("systemd-rejected-unit-management-contracts", "systemd")
    owners = folder / "etc/systemd/system"
    owners.mkdir(parents=True)
    (owners / "recurring.timer").symlink_to("recurring.timer")
    plain = write(folder / "raw.fixture", "No supported suffix.\n")
    for case, args, why in (
        ("self-referential-timer", ["enable", "recurring.timer"], "The alias cycles to itself and no absent backing unit is established"),
        ("link-nonunit-extension", ["link", str(plain)], "Link requires a recognized unit suffix"),
        ("pending-manager-only-method", ["unset-environment", "VARIABLE"], "Manager environment cannot be altered in offline mode"),
        ("unsupported-preset-enumeration", ["--preset-mode=mixed+", "preset", "catalog.target"], "The preset mode is outside the supported values"),
        ("invalid-output-enumeration", ["--output=trace-fixture", "list-unit-files"], "The output format selector is unrecognized"),
    ):
        yield run(case, UNKNOWN, "systemctl", [f"--root={folder}", *args], [why], why,
                  context_root=folder)


def python():
    yield from scripts("python-runtime-bindings-and-application-controls", "python", "python3", (
        ("missing-namespace-component", "python.module_missing", 'import xml.not_a_real_component',
         "The standard xml namespace does not contain the requested extension"),
        ("absent-library-binding", "python.import_symbol_missing", 'from calendar import task_window_index',
         "The installed calendar module does not expose the authored binding"),
        ("bad-dictionary-configuration", "python.value_error", 'dict([("older", "newer", "newest")])',
         "A mapping initializer has three fields instead of two"),
        ("non-integral-range-length", "python.type_error", 'range("end")',
         "Range requires an integer index instead of a string"),
        ("library-grammar-error", "python.syntax_error", 'with open("local") as item\n    pass',
         "The with statement header lacks a terminating colon"),
        ("runtime-source-identity", UNKNOWN, 'export_map: int = missing_configuration_value',
         "The application attempts to read an undefined local name"),
        ("protocol-token-underflow", UNKNOWN, 'new_entries: tuple = (); next(iter(new_entries))',
         "The local iterator is exhausted"),
        ("numeric-projection-overflow", UNKNOWN, 'int(2.0) ** 10000 / 0',
         "The evaluated arithmetic syntax divides by zero"),
        ("loopback-state-key", UNKNOWN, 'settings_dict = {"enabled": 1}; settings_dict["boot"]',
         "The looked-up key is absent from a valid application dictionary"),
        ("unknown-registration-contract", UNKNOWN, 'raise RuntimeError("application registration requires a completion marker")',
         "The application emitted an unsupported runtime failure"),
    ))


def git():
    folder, run = fixture("git-missing-revision-consumers", "git")
    make_git_repo(folder)
    for case, args, why in (
        ("cat-file-reference", ["cat-file", "-t", "refs/tags/final-snapshot"], "No tag object has the named reference"),
        ("switch-reference", ["switch", "missing-review-branch"], "A requested branch is absent from the repository"),
        ("diff-revision", ["diff", "refs/heads/not-created-review", "HEAD", "--"], "The first explicit revision has no ref"),
        ("rev-list-revision", ["rev-list", "refs/tags/no-published-release"], "The object walk references an absent tag"),
        ("checkout-ref-explicit", ["checkout", "refs/heads/staged-preview"], "The authored branch path cannot be resolved"),
    ):
        yield run(case, "git.reference_missing", "git", args, [why], why)
    folder, run = fixture("git-rejected-operations-after-setup", "git")
    make_git_repo(folder)
    write(folder / "markup", "Plain uncommitted input.\n")
    for case, args, why in (
        ("bad-hash-type", ["hash-object", "-t", "fictional-tree-type", "markup"], "Git does not support the requested object type"),
        ("config-parse-failure", ["config", "--file", "markup", "--list"], "The provided text does not use Git config syntax"),
        ("status-conflicting-rename", ["branch", "-m", "not-a-valid^branch"], "The requested branch name violates Git's grammar"),
        ("configured-remote-not-found", ["remote", "get-url", "project-ref-not-configured"], "The repository does not have a named remote"),
        ("explicit-blob-member-missing", ["cat-file", "-e", "HEAD:absent-plan"], "The commit exists but the specific indexed member does not"),
    ):
        yield run(case, UNKNOWN, "git", args, [why], why)


def node():
    yield from scripts("node-configuration-and-application-errors", "nodejs", "node", (
        ("absent-scope-module", "node.module_missing", 'require("@company-fixture/unpublished-adapter")',
         "The scoped module is absent from the fixture installation"),
        ("loader-entry-terminated", "node.module_missing", 'require("./required-entry.cjs")',
         "The CommonJS loader was given a missing relative file"),
        ("invalid-dictionary-global-type", "node.type_error", 'Object.getPrototypeOf(undefined)',
         "The target must be an object"),
        ("invalid-array-sort-contract", "node.type_error", 'new Uint8Array(3).sort(17)',
         "TypedArray sorting requires a comparator function"),
        ("noncallable-bound-function", "node.type_error", 'Function.prototype.bind.call(42, {})',
         "Function binding requires a callable receiver"),
        ("bad-encoder-data", UNKNOWN, 'encodeURI("\\uD800")',
         "The unpaired surrogate is unsupported by the URI encoder"),
        ("invalid-array-window", UNKNOWN, 'const buffer = new ArrayBuffer(4); new DataView(buffer, 1, 9)',
         "The byte window exceeds the corresponding ArrayBuffer"),
        ("normal-application-check", UNKNOWN, 'const expected = new Set(["cached"]); require("node:assert").ok(expected.has("queued"))',
         "The application fixture fails its own expected membership check"),
        ("bad-regex-options", UNKNOWN, 'new RegExp("safe", "XY")',
         "The invalid regular-expression flags are rejected"),
        ("unbound-property-registry", UNKNOWN, 'const active = libraryRegistry.readers[0];',
         "The authored application never binds the libraryRegistry identifier"),
    ))


def filesystem():
    folder, run = fixture("filesystem-create-and-projected-path-boundaries", "filesystem")
    source = write(folder / "attribute", "fixture file\n")
    (folder / "localdir").mkdir()
    for case, expected, tool, args, why in (
        ("directory-create-existing-file", "filesystem.already_exists", "mkdir", [source.name],
         "The requested directory path is occupied by a regular file"),
        ("same-target-link-create", "filesystem.already_exists", "ln", [source.name, "localdir"],
         "A basename collision already exists inside the target directory"),
        ("absent-stat-path", "filesystem.path_missing", "stat", ["localdir/never-observed"],
         "The path's parent exists and the entry does not"),
        ("absent-read-variant", "filesystem.path_missing", "cat", ["localdir/never-read-this"],
         "The file supplied to the content reader does not exist"),
        ("non-directory-ancestor", "filesystem.not_directory", "cat", ["attribute/new/entry"],
         "An existing ancestor of the requested path is a regular file"),
    ):
        if case == "same-target-link-create":
            write(folder / "localdir" / source.name, "different contents\n")
        yield run(case, expected, tool, args, [why], why)
    folder, run = fixture("filesystem-read-unsupported-operation-controls", "filesystem")
    source = write(folder / "regular", "fixture text\n")
    (folder / "target").mkdir()
    write(folder / "target" / "member", "member\n")
    for case, tool, args, why in (
        ("nonempty-directory-rmdir", "rmdir", ["--verbose", "target"], "The directory being removed is not empty"),
        ("missing-raw-link", "readlink", ["--verbose", "absent-input"], "No raw symlink exists at the specified pathname"),
        ("unsupported-stat-time-format", "stat", ["--fixture-time-format", source.name], "The option does not exist"),
        ("mkdir-invalid-mode", "mkdir", ["-m", "fictional", "newdir"], "The provided file mode is invalid"),
        ("unknown-cp-backup-enumeration", "cp", ["--backup=aspirational", source.name, "dst"], "The copy backup control is invalid"),
    ):
        yield run(case, UNKNOWN, tool, args, [why], why)


def rust_build():
    yield from scripts("rust-imports-and-incompatible-coercions", "rust_build", "rustc", (
        ("library-module-does-not-exist", "rust.unresolved_import", 'use std::capture_reports::archive; fn main(){}',
         "The named standard-library module does not exist"),
        ("local-binding-import-missing", "rust.unresolved_import", 'mod data { pub const CURRENT: i32=1; } use data::PAST; fn main(){}',
         "The local module has a different public constant"),
        ("borrow-across-owning-consumer", "rust.borrow_conflict", 'fn main(){ let v=vec![1]; let r=&v[0]; drop(v); println!("{r}"); }',
         "The vector is consumed while its borrowed element remains used"),
        ("bool-branch-expression", "rust.type_mismatch", 'fn main(){ let _: bool = if true { "yes" } else { "no" }; }',
         "Both branches return strings where a Boolean is required"),
        ("callback-argument-type-mismatch", "rust.type_mismatch", 'fn main(){ let map=|x: u8| x; let _=map(1.0_f32); }',
         "The closure expects a byte and receives a float"),
        ("illegal-return-placement", UNKNOWN, 'const N: u64 = return 0; fn main(){}',
         "A return statement has no surrounding function in this expression"),
        ("invalid-digit-in-literal", UNKNOWN, 'fn main(){ let _ = 0b102; }',
         "Binary numeric literals cannot contain the digit 2"),
        ("private-field-invalid-access", UNKNOWN, 'mod r {pub struct T {v:i32}} fn main(){ let _=r::T{v:2}; }',
         "A struct field cannot be initialized outside its visibility boundary"),
        ("invalid-function-parameter-shape", UNKNOWN, 'fn main(){ fn validate(a: bool, b: bool){} validate(false); }',
         "A required argument is missing from the authored call"),
        ("simultaneous-type-and-name-failure", UNKNOWN,
         'use std::unexpected_catalog; fn main(){ let _length: u8 = "twenty"; }',
         "The same compile invocation has an unresolved import and an independent type mismatch"),
    ))


def package_managers():
    folder, run = fixture("apt-release-metadata-contracts", "package_managers")
    from controlled_fixtures import apt_configuration
    env, config = apt_configuration(folder)
    for case, suite in (("development-release", "testing"), ("stable-updates", "stable-updates"),
                        ("omitted-security-release", "recommended-security"),
                        ("absent-experimental-release", "experimental-staging"),
                        ("removed-preview-suite", "old-release-preview")):
        repo = folder / ("repo-" + case)
        repo.mkdir()
        source = write(folder / ("source-" + case), f"deb file:{repo} {suite} main\n")
        lists = folder / ("lists-" + case)
        lists.mkdir()
        source_parts = folder / "extra-sources"
        source_parts.mkdir(exist_ok=True)
        why = require(not (repo / "dists" / suite / "Release").exists(),
                      "The configured file repository is isolated and lacks required Release metadata")
        args = ["-o", f"Dir::State::Lists={lists}", "-o", f"Dir::Etc::sourcelist={source}",
                "-o", f"Dir::Etc::sourceparts={source_parts}", "update"]
        yield run(case, "apt.repository_metadata", "apt-get", args, [config, why], why, env=env)
    folder, run = fixture("apt-configuration-argument-controls", "package_managers")
    env, config, options = offline_package_index(folder)
    write(folder / "local-config.fixture", 'APT::Architecture "amd64" extra-junk\n')
    for case, args, why in (
        ("malformed-command-override", ["-o", "ValueWithoutEquals", "check"],
         "Override syntax requires a key-value assignment"),
        ("invalid-release-option", ["--target-release"], "The release selector lacks a required argument"),
        ("unsupported-satisfaction-form", ["reverse-verify"], "No operation has the requested CLI name"),
        ("invalid-quiet-option-number", ["-q=unavailable", "check"], "Quiet level must be a supported numerical value"),
        ("malformed-config-file-declaration", ["--config-file=local-config.fixture", "check"],
         "The isolated config file contains a malformed assignment"),
    ):
        yield run(case, UNKNOWN, "apt-get", [*options, *args], [config, why], why, env=env)


def containers():
    folder, run = fixture("docker-different-local-validation-planes", "containers")
    with socket.socket(socket.AF_UNIX) as endpoint:
        target = folder / "waiting.socket"
        endpoint.bind(str(target))
        why = "The fixture socket exists but has no listening daemon"
        yield run("inspect-daemon-socket", "docker.daemon_unavailable", "docker",
                  ["-H", f"unix://{target}", "image", "ls"], [why], why)
    for case, mount, why in (
        ("invalid-tmpfs-byte-count", "type=tmpfs,target=/inside,tmpfs-size=large", "Size metadata needs a numeric capacity"),
        ("invalid-tmpfs-permission", "type=tmpfs,target=/inside,tmpfs-mode=numeric", "Tmpfs mode metadata needs a mode"),
        ("invalid-mount-cache-key", "type=volume,target=/inside,cache-schema=version2", "The mount schema has no cache-schema key"),
        ("invalid-volume-copy-control", "type=volume,target=/inside,volume-nocopy=irrelevant", "A volume copy flag needs a Boolean"),
    ):
        yield run(case, "docker.mount_invalid", "docker", ["run", "--mount", mount, "unavailable-image"],
                  [why], why)
    folder, run = fixture("docker-client-argument-contracts-without-engine", "containers")
    env = {"DOCKER_CONFIG": str(folder / "client")}
    for case, args, why in (
        ("inspect-truncated-volume-command", ["volume", "rm"], "The operation needs one or more targets"),
        ("copy-missing-target", ["cp", "unavailable-container:/body"], "Copy requires source and destination"),
        ("network-unknown-operation", ["network", "prune", "--made-up-policy"], "The option does not exist"),
        ("container-update-missing-object", ["update", "--restart", "always"], "The operation lacks a container argument"),
        ("invalid-scope-filter", ["volume", "ls", "--scope", "nonexistent"], "The command lacks a scope option"),
    ):
        yield run(case, UNKNOWN, "docker", args, [why], why, env=env)


def networking():
    _, run = fixture("network-local-application-precondition-failures", "networking")

    class Origin(BaseHTTPRequestHandler):
        def do_GET(self):
            status = {
                "/payment": 402, "/deadline": 408, "/revision": 412,
                "/expectation": 417, "/lock": 423,
            }.get(self.path, 204)
            self.send_response(status)
            self.end_headers()

        def log_message(self, *_args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 44063), Origin) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            for route, status in (("payment", 402), ("deadline", 408), ("revision", 412),
                                  ("expectation", 417), ("lock", 423)):
                why = f"The isolated origin rejects this application precondition with HTTP {status}"
                yield run(route, "network.http_error", "curl",
                          ["-fsS", "--max-time", "3", f"http://127.0.0.1:44063/{route}"],
                          [why], why)
        finally:
            server.shutdown()
            thread.join()

    _, run = fixture("network-client-bounded-configuration-controls", "networking")
    for case, args, why in (
        ("bad-parallel-count", ["--parallel-max", "invalid", "http://127.0.0.1"],
         "Concurrent transfer count is not a positive number"),
        ("bad-continue-position", ["--continue-at", "xyz", "http://127.0.0.1"],
         "The resume offset is not numeric"),
        ("unknown-http-version", ["--http-9.9", "http://127.0.0.1"],
         "The incompatible selector is not a valid HTTP flag"),
        ("invalid-file-size-bounds", ["--max-filesize", "unknown-size", "http://127.0.0.1"],
         "The maximum file size is not numeric"),
        ("bad-redirect-bound", ["--max-redirs", "Infinity", "http://127.0.0.1"],
         "The redirect maximum argument must be numeric"),
    ):
        yield run(case, UNKNOWN, "curl", ["-fsS", *args], [why], why)


def hardware_security():
    folder, run = fixture("permission-read-write-and-search", "hardware_security")
    write(folder / "mask-owner", "read-only fixture data\n").chmod(0o400)
    write(folder / "mask-group", "no-read fixture data\n").chmod(0)
    (folder / "opaque-dir").mkdir()
    write(folder / "opaque-dir" / "target", "inside fixture directory\n")
    (folder / "opaque-dir").chmod(0o600)
    for case, program, args, why in (
        ("shell-input-denied", "bash", ["--noprofile", "--norc", "-c", ": < mask-group"],
         "The file exists and does not grant read permission"),
        ("shell-output-denied", "bash", ["--noprofile", "--norc", "-c", "printf x > mask-owner"],
         "The destination exists and grants no write permission"),
        ("python-cannot-search-ancestor", "python3", ["-I", "-S", "-c", 'open("opaque-dir/target")'],
         "The enclosing directory does not grant search permission"),
        ("copy-cannot-search-destination", "cp", ["mask-owner", "opaque-dir/copy"],
         "The requested destination's directory denies search permission"),
        ("python-no-write-to-owner-file", "python3", ["-I", "-S", "-c", 'open("mask-owner", "w")'],
         "The destination file does not grant write access"),
    ):
        yield run(case, "system.permission_denied", program, args, [why], why)
    folder, run = fixture("hardware-inventory-unrelated-cli-validation", "hardware_security")
    for case, program, args, why in (
        ("lscpu-unsupported-filter", "lscpu", ["--bad-inventory-filter"], "No such inventory filter"),
        ("unknown-kernel-identity-option", "uname", ["--registry-mode"], "No such kernel identity selector"),
        ("unknown-binary-magic-selector", "file", ["--hardware-metadata-format"], "No such file classifier format option"),
        ("unavailable-CPU-view-column", "lscpu", ["--parse=UNKNOWN_COLUMN_VALUE"], "No such CPU inventory column"),
        ("modinfo-unsupported-property-selector", "modinfo", ["--metadata-filtering-policy"], "No such module metadata option"),
    ):
        yield run(case.lower(), UNKNOWN, program, args, [why], why)


FIXTURES = tuple(map(observable, (networking, python, git, node, package_managers, containers,
                                  filesystem, rust_build, systemd, shell, storage, hardware_security)))
