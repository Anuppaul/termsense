"""Fresh, replayable execution families for contextual diagnostics."""

from functools import partial
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import socket
from threading import Thread

from controlled_fixtures import (
    GIT_SETUP, ROOT, UNKNOWN, apt_configuration, make_git_repo, require, run_case, setup, write,
)

observe_case = None


def executed(family, domain, case, expected, tool, arguments, preconditions, justification, *,
             cwd, env=None, context_root=None):
    row = run_case(family, "validation", domain, case, expected, tool, arguments,
                   preconditions, justification, cwd=cwd, env=env)
    if context_root is not None:
        row["context_root"] = str(context_root)
    if observe_case is not None:
        observe_case(row)
    return row


def fixture(name, domain):
    family = "context-" + name
    tag = hashlib.sha256(family.encode("ascii")).hexdigest()[:12]
    ROOT.mkdir(mode=0o700, exist_ok=True)
    folder = ROOT / ("workspace-" + tag)
    folder.mkdir(mode=0o700)
    return folder, partial(executed, family, domain, cwd=folder)


def scripts(name, domain, program, cases, setup_files=None):
    options = {
        "bash": ["--noprofile", "--norc"],
        "node": [],
        "python3": ["-I", "-S"],
        "rustc": ["--crate-name", "fixture", "--edition=2021", "--emit=metadata"],
    }[program]
    workspaces = {}
    for index, (case, expected, source, why) in enumerate(cases):
        cohort = "application-boundaries" if expected == UNKNOWN else "diagnostic-inputs"
        if cohort not in workspaces:
            folder, run = fixture(f"{name}-{cohort}", domain)
            workspaces[cohort] = folder, run
            if expected != UNKNOWN or program == "node":
                for filename, contents in (setup_files or {}).items():
                    if contents is None:
                        (folder / filename).mkdir()
                    else:
                        write(folder / filename, contents)
        folder, run = workspaces[cohort]
        path = write(folder / f"entry-{index}", source + "\n")
        yield run(case, expected, program, [*options, path.name],
                  [require(path.read_text() == source + "\n", "Recorded fixture source is intact"), why],
                  why)


def systemd():
    folder, run = fixture("offline-unit-file-absence", "systemd")
    unit_tree = folder / "etc/systemd/system"
    unit_tree.mkdir(parents=True)
    for case, verb, unit in (
        ("direct-enable", "enable", "weather.service"),
        ("read-timer-state", "is-enabled", "quarterly.timer"),
        ("enable-instance", "enable", "scan@local.service"),
    ):
        missing = require(not any(unit_tree.iterdir()), "The offline systemd unit tree is empty")
        yield run(case, "systemd.unit_missing", "systemctl", [f"--root={folder}", verb, unit],
                  [missing], "The requested unit has no entry or backing unit in the offline root.",
                  context_root=folder)

    folder, run = fixture("offline-managed-alias-chains", "systemd")
    unit_tree = folder / "etc/systemd/system"
    unit_tree.mkdir(parents=True)
    (unit_tree / "jump.service").symlink_to("backing.service")
    (unit_tree / "alias.service").symlink_to("jump.service")
    (unit_tree / "listener.socket").symlink_to("backing.socket")
    (unit_tree / "cache.timer").symlink_to("backing.timer")
    for case, verb, unit, absent in (
        ("two-hop-service-alias", "enable", "alias.service", "backing.service"),
        ("socket-enable-alias", "enable", "listener.socket", "backing.socket"),
        ("timer-enable-alias", "enable", "cache.timer", "backing.timer"),
    ):
        unresolved = require((unit_tree / unit).is_symlink() and not (unit_tree / unit).exists()
                             and not (unit_tree / absent).exists(),
                             "The tested alias exists as a symlink and its contained target is absent")
        yield run(case, "systemd.unit_missing", "systemctl", [f"--root={folder}", verb, unit],
                  [unresolved], "The offline unit lookup reaches a contained dangling alias.",
                  context_root=folder)

    folder, run = fixture("offline-unit-link-and-metadata-boundaries", "systemd")
    unit_tree = folder / "etc/systemd/system"
    unit_tree.mkdir(parents=True)
    (unit_tree / "loop-one.service").symlink_to("loop-two.service")
    (unit_tree / "loop-two.service").symlink_to("loop-one.service")
    yield run("cyclic-alias", UNKNOWN, "systemctl", [f"--root={folder}", "enable", "loop-one.service"],
              [require((unit_tree / "loop-two.service").readlink() == Path("loop-one.service"),
                       "The offline aliases point to one another")],
              "A cycle does not establish an absent backing unit.", context_root=folder)
    stub = write(folder / "metadata.txt", "There is no service file here.\n")
    for case, arguments, why in (
        ("invalid-unit-type", ["link", str(stub)], "The explicit operand has an unsupported unit suffix"),
        ("unsupported-daemon-reload", ["daemon-reload"], "The verb requires a running manager, not an offline root"),
        ("invalid-preset-selector", ["--preset-mode=unexpected", "enable", "missing*.service"],
         "Preset mode is outside the supported enumeration"),
        ("invalid-transport", ["--transport=absent", "enable", "local.service"], "Transport flag is unsupported"),
    ):
        yield run(case, UNKNOWN, "systemctl", [f"--root={folder}", *arguments], [why], why,
                  context_root=folder)


def storage():
    folder, run = fixture("isolated-device-inventory-paths", "storage")
    (folder / "directory").mkdir()
    (folder / "branch").mkdir()
    (folder / "broken").symlink_to("not-created")
    for case, target, flags in (
        ("absent-leaf", folder / "directory" / "node", ["--list"]),
        ("missing-prefix", folder / "missing" / "prefix" / "dev", ["--nodeps"]),
        ("missing-alias-target", folder / "broken", []),
        ("missing-with-raw-columns", folder / "branch" / "volume", ["--raw", "--output", "NAME"]),
        ("missing-json-inventory", folder / "partition", ["--json"]),
    ):
        missing = require(not target.exists(), "The explicit device operand does not resolve in the isolated fixture")
        yield run(case, "storage.device_missing", "lsblk", [*flags, "--", str(target)], [missing],
                  "The device inventory cannot resolve the isolated path to a device.",
                  context_root=folder)

    folder, run = fixture("isolated-device-kind-confounders", "storage")
    regular = write(folder / "config", "This is a regular text file.\n")
    empty = write(folder / "image", "")
    (folder / "alias").symlink_to(regular.name)
    (folder / "directory").mkdir()
    os.mkfifo(folder / "fifo", 0o600)
    for case, path in (
        ("regular-text", regular), ("empty-image", empty), ("regular-symlink", folder / "alias"),
        ("present-directory", folder / "directory"), ("present-fifo", folder / "fifo"),
    ):
        checked = require(path.exists(), "The specified path currently exists and is not a block device")
        yield run(case, UNKNOWN, "lsblk", ["--", str(path)], [checked],
                  "The existing operand is outside supported device-missing diagnosis.",
                  context_root=folder)
    yield run("invalid-inventory-columns", UNKNOWN, "lsblk", ["--output", "NO_DEVICE_FIELD"],
              ["The example requests a nonexistent inventory column"],
              "The tool rejected the output contract without inspecting a specified device.",
              context_root=folder)


def shell():
    yield from scripts("shell-indirect-variable-shapes", "shell", "bash", (
        ("empty-name", "shell.expansion_error", 'pointer=""; printf "%s" "${!pointer}"',
         "The indirect expansion has an empty variable reference"),
        ("punctuation-name", "shell.expansion_error", 'pointer="one-two"; printf "%s" "${!pointer}"',
         "The indirect expansion targets a string which is not a valid variable identifier"),
        ("missing-reference-array", "shell.expansion_error", 'declare -a state=("bad-name"); printf "%s" "${!state[0]}"',
         "The reference operand is an array element whose value is invalid as a variable identifier"),
        ("unbound-nounset-target", "shell.expansion_error", 'set -u; pointer=run_state; echo "${!pointer}"',
         "The pointer names an ordinary variable which nounset verifies is unset"),
        ("function-binding", "shell.expansion_error",
         'lookup() { local reference="false?"; printf "%s\n" "${!reference}"; }; lookup',
         "The function declares a local reference with an invalid identifier"),
        ("invalid-parameter-expression", "shell.expansion_error", 'printf "%s" "${data!}"',
         "The requested parameter expansion operator is invalid"),
    ))
    yield from scripts("shell-parser-and-control-cohorts", "shell", "bash", (
        ("unexpected-close", "shell.syntax_error", 'while true; do :; fi',
         "The while compound command ends with the wrong reserved word"),
        ("invalid-identifier", "shell.invalid_identifier", 'read -r "not-a-variable" <<< "input"',
         "The read builtin is given a syntactically invalid identifier"),
        ("invalid-fd", UNKNOWN, 'exec 9>&88',
         "The command tries to duplicate a file descriptor not opened by the fixture"),
        ("missing-directory-stack", UNKNOWN, 'popd +3',
         "The isolated shell has not populated the requested directory stack position"),
        ("unsupported-shopt", UNKNOWN, 'shopt -s nonexistent_fixture_option',
         "The shell options registry has no entry for the supplied option"),
        ("read-unavailable-option", "shell.argument_error", 'read -z output',
         "The invocation supplies an unsupported option to the read builtin"),
        ("integer-operand-contract", UNKNOWN, 'test fifteen -eq 3',
         "An integer comparison has a non-integer operand"),
    ))


def python():
    yield from scripts("python-real-local-module-namespace", "python", "python3", (
        ("module-absent", "python.module_missing",
         'import sys; sys.path.insert(0, "."); import absent_local_extension',
         "The local package directory and interpreter do not supply the imported package"),
        ("nonexistent-imported-name", "python.import_symbol_missing",
         'import sys; sys.path.insert(0, "."); from reporting import old_key',
         "A present module does not export the requested symbol"),
        ("self-referential-local-import", "python.circular_import",
         'import sys; sys.path.insert(0, "."); from linking import event',
         "Two concrete modules import names from one another before initialization"),
        ("invalid-grammar-block", "python.syntax_error", 'class Sample:\n    pass\nfinally: pass',
         "The file contains a finally clause without an associated try block"),
        ("invalid-capture-context", "python.syntax_error", 'for x in [1]:\n    return x',
         "The authored file returns outside of any function"),
        ("not-implemented-protocol", "python.type_error",
         'from collections.abc import Mapping; Mapping()',
         "Python rejects direct construction of an abstract protocol as a type failure"),
        ("invalid-encoded-sequence", UNKNOWN, 'bytes([255]).decode("utf-8")',
         "The lone byte is outside valid UTF-8 initial byte ranges"),
        ("malformed-lookup", UNKNOWN, 'records = {"ready": "a"}; records["settled"]',
         "A dictionary contains a different key from the one requested"),
        ("bad-target-attribute", UNKNOWN, 'class Slot: pass\ninstance = Slot(); instance.archived',
         "The target class has no declared or assigned archived attribute"),
        ("iterator-empty", UNKNOWN, 'next(iter([]))',
         "The iterator was created from an empty list"),
        ("complex-arithmetic-overflow", UNKNOWN, 'pow(10.0, 10000.0)',
         "The float range cannot represent the arithmetic result"),
        ("handled-import-followed-by-runtime-termination", UNKNOWN,
         'try:\n    import root_missing_x\nexcept ImportError:\n    import traceback; traceback.print_exc()\n'
         'raise RuntimeError("application mode unavailable")',
         "The real import exception is handled before a separate terminal runtime failure"),
    ), setup_files={
        "reporting.py": "new_key = 1\n",
        "linking.py": "from dependent import result\nevent = 2\n",
        "dependent.py": "from linking import event\nresult = 3\n",
    })


def git():
    folder, run = fixture("git-independent-history-merges", "git")
    make_git_repo(folder)
    setup("git", ["checkout", "--orphan", "secondary"], folder)
    setup("git", ["rm", "-qrf", "."], folder)
    write(folder / "second-entry", "different root history\n")
    setup("git", ["add", "second-entry"], folder)
    setup("git", ["commit", "-qm", "independent origin"], folder, GIT_SETUP)
    setup("git", ["checkout", "fixture-main"], folder)
    checked = require(setup("git", ["rev-list", "--all"], folder).count(b"\n") == 2,
                      "The fixture repository contains two independent root commits")
    yield run("unrelated-merge", "git.unrelated_histories", "git", ["merge", "secondary"],
              [checked], "Neither independent root commit is an ancestor of the other.")
    for case, args, why in (
        ("missing-pathspec-switch", ["checkout", "catalog-section"], "The pathspec and branch name are absent"),
        ("missing-reference-object", ["show", "refs/tags/uncreated-revision"], "The requested tag reference does not exist"),
        ("missing-commitish-log", ["log", "refs/heads/unfinished-branch", "--"], "No branch was created with this reference"),
    ):
        yield run(case, "git.reference_missing", "git", args, [why], why)
    folder, run = fixture("git-repository-operation-contracts", "git")
    make_git_repo(folder)
    for case, args, why in (
        ("invalid-object-format-selector", ["rev-parse", "--show-object-format=bogus"],
         "The object format storage selector is unsupported"),
        ("wrong-manual-section", ["cat-file", "-e", "HEAD:never-created-path"],
         "The commit exists but cannot contain the requested path"),
        ("bare-object-is-not-a-commit", ["archive", "--format=fixture", "HEAD"],
         "The existing HEAD is supplied to an unavailable archive output format"),
        ("rejected-git-revision-file", ["apply", "no-patch-input"],
         "The patch input cannot be located before Git can inspect it"),
        ("bad-git-path-following-separator", ["add", "--", "fixture-never-created"],
         "The named file is absent and there is no matching indexed path"),
    ):
        yield run(case.lower(), UNKNOWN, "git", args, [why], why)


def node():
    yield from scripts("node-package-exports-and-bindings", "nodejs", "node", (
        ("missing-main", "node.module_missing", 'require("./package-a")',
         "The package metadata points to a local main file which is not present"),
        ("missing-nested-package", "node.module_missing", 'require("./package-b/index.js")',
         "A present package requires a relative file which is not present"),
        ("esm-adapter-not-supported", "node.esm_incompatible", 'require("./next.mjs")',
         "The program's CommonJS require is incompatible with the authored ESM adapter"),
        ("node-generated-type", "node.type_error", 'Reflect.apply(null, undefined, [])',
         "The authored Reflect operation has no callable target"),
        ("node-invalid-integer-reference", "node.type_error", 'Reflect.set(4, "slot", true)',
         "The authored Reflect mutation has a primitive target"),
        ("read-only-proxy", UNKNOWN, 'new Proxy({}, {get(){ throw new Error("flag unavailable"); }}).count',
         "A proxy callback explicitly rejects the request using an untyped application error"),
        ("incompatible-number-range", UNKNOWN, 'Buffer.alloc(4).readInt8(90)',
         "Buffer indexing cannot access this offset"),
        ("bigint-arithmetic", UNKNOWN, 'BigInt(1) / BigInt(0)',
         "The requested exact integer divisor is zero"),
        ("nonexistent-module-subpath", UNKNOWN, 'require("package-c/internal")',
         "Package export metadata denies the declared subpath while the package exists"),
        ("node-explicit-uri-decoding", UNKNOWN, 'decodeURIComponent("%FF")',
         "The encoded URI bytes are invalid for the requested decoder"),
    ), setup_files={
        "package-a": None,
        "package-b": None,
        "node_modules": None,
        "package-a/package.json": '{"main":"missing-handler.js"}',
        "package-b/index.js": 'module.exports = require("./absent-child")',
        "node_modules/package-c": None,
        "node_modules/package-c/package.json": '{"exports":{"./public":"./public.js"}}',
        "next.mjs": 'export const active = true;',
    })


def filesystem():
    folder, run = fixture("filesystem-existing-kind-and-ancestor", "filesystem")
    write(folder / "payload", "ordinary data\n")
    (folder / "redirect").symlink_to("payload")
    (folder / "tree").mkdir()
    (folder / "wrapper").mkdir()
    write(folder / "wrapper" / "leaf", "body\n")
    for case, expected, tool, argv, why in (
        ("file-through-inventory-link", "filesystem.not_directory", "stat", ["redirect/entry"],
         "The symlink resolves to a regular file which cannot contain a child"),
        ("file-through-content-link", "filesystem.not_directory", "cat", ["redirect/nested/body"],
         "The path crosses a file where the next component requires a directory"),
        ("directory-stream-cat", "filesystem.is_directory", "cat", ["tree"],
         "The stream operand is an existing directory"),
        ("directory-stream-head", "filesystem.is_directory", "head", ["wrapper"],
         "The stream operand exists but cannot be read as an ordinary stream"),
        ("directory-stream-tail", "filesystem.is_directory", "tail", ["tree"],
         "The stream operand is a directory and has no plain byte stream"),
    ):
        yield run(case, expected, tool, argv, [why], why)
    folder, run = fixture("filesystem-invalid-operation-contracts", "filesystem")
    (folder / "tree").mkdir()
    (folder / "wrapper").mkdir()
    write(folder / "payload", "ordinary content\n")
    for case, expected, tool, argv, why in (
        ("remove-by-unlink", UNKNOWN, "unlink", ["wrapper"],
         "The fixture invokes the unlink-only utility on an existing directory"),
        ("copy-target-existing-folder-contract", UNKNOWN, "cp", ["-T", "payload", "tree"],
         "The destination is a directory and the invocation requires a file target"),
        ("manage-dir-numeric-mode", UNKNOWN, "chmod", ["not-octal", "tree"],
         "The mode selector fails validation before modifying the fixture mode"),
        ("read-invalid-option", UNKNOWN, "wc", ["--unknown-property", "payload"],
         "The utility stops while interpreting an unsupported option"),
        ("unsupported-path-mode", UNKNOWN, "realpath", ["--no-such-path-mode", "tree"],
         "The utility does not support the requested output contract"),
    ):
        yield run(case, expected, tool, argv, [why], why)


def rust_build():
    yield from scripts("rust-concrete-mutability-and-projection", "rust_build", "rustc", (
        ("mutable-through-shared-reference", "rust.borrow_conflict", 'fn main(){ let x=&vec![1]; x.push(2); }',
         "The program tries to mutate through a shared reference"),
        ("assignment-during-borrow", "rust.borrow_conflict",
         'fn main(){ let mut thing = 1; let borrowed = &thing; thing = 3; println!("{borrowed}"); }',
         "The expression assigns while a reference must remain usable"),
        ("returns-borrowed-local", "rust.borrow_conflict",
         'fn invalid() -> &\'static i32 { let count = 5; &count } fn main(){}',
         "The expression returns a reference to function-local data"),
        ("captured-field-type", "rust.type_mismatch",
         'struct Meter { reading: f32 } fn main(){ let _ = Meter{reading:false}; }',
         "The named field is initialized with the wrong type"),
        ("typed-tuple-selection", "rust.type_mismatch", 'fn take(_: String) {} fn main(){ take((1, "a").1); }',
         "The selected tuple element is borrowed while the function needs an owned string"),
        ("control-break-outside-loop", UNKNOWN, 'fn main(){ break; }',
         "The code uses loop control outside a loop"),
        ("missing-async-context", UNKNOWN, 'async fn work(){} fn main(){ work().await; }',
         "A synchronous function cannot await a future"),
        ("conflicting-inherent-methods", UNKNOWN,
         'struct X; impl X {fn test(){} fn test(){}} fn main(){}',
         "The same inherent method is declared twice within one type"),
        ("unknown-visibility-level", UNKNOWN, 'fn main(){ pub(nearby) fn locate(){} }',
         "The authored source specifies a nonexistent visibility qualifier"),
        ("unsupported-owned-method", UNKNOWN, 'fn main(){ let x=vec![2_i32]; x.management_summary(); }',
         "The program calls an unavailable method for this type"),
    ))


def offline_package_index(folder):
    env, apt_checked = apt_configuration(folder)
    lists = folder / "empty-list"
    lists.mkdir()
    sources = write(folder / "sources.list", "")
    source_parts = folder / "sources.d"
    source_parts.mkdir()
    options = ["-o", f"Dir::State::Lists={lists}", "-o", f"Dir::Etc::sourcelist={sources}",
               "-o", f"Dir::Etc::sourceparts={source_parts}"]
    return env, apt_checked, options


def package_managers():
    folder, run = fixture("package-catalog-descriptor-fixtures", "package_managers")
    env, apt_checked, options = offline_package_index(folder)
    for case, args, why in (
        ("missing-virtual-name", ["install", "termsense-page-preview-virtual"], "The isolated APT index has no provider"),
        ("missing-versioned-name", ["install", "termsense-build-notes=3.14"], "Neither package nor version is available in the fixture index"),
        ("missing-target-architecture", ["install", "termsense-fixture-runtime:amd64"], "The architecture-scoped package is absent in the isolated index"),
        ("missing-requested-version", ["install", "termsense-fixture-contract=1.1"], "The fixture has no version satisfying the specified relation"),
        ("missing-for-build-relations", ["install", "termsense-unit-fixture"], "The requested direct package is absent from the isolated catalog"),
    ):
        yield run(case, "apt.package_unavailable", "apt-get", [*options, "--simulate", *args], [apt_checked, why], why, env=env)
    folder, run = fixture("package-cli-and-release-contracts", "package_managers")
    env, apt_checked, options = offline_package_index(folder)
    for case, args, why in (
        ("unrecognized-option", ["-o", "APT::Architecture=amd64", "--no-configurable-fixture"],
         "The CLI option is not defined by apt"),
        ("missing-mode-argument", ["--with-source"], "The source option requires an argument"),
        ("nonexistent-operation", ["fetch-selection"], "The selected operation does not exist"),
        ("incompatible-metadata-selector", ["-t", "absent-track", "upgrade"],
         "The selected track does not exist in the empty fixture catalog"),
        ("refuse-missing-config-file", ["-c", "configuration-not-installed", "--version"],
         "The explicitly requested config file is missing"),
    ):
        yield run(case, UNKNOWN, "apt-get", [*options, *args], [apt_checked, why], why, env=env)


def containers():
    folder, run = fixture("container-transport-isolated-refusal", "containers")
    with socket.socket() as bound:
        bound.bind(("127.0.0.1", 44062))
        location = "tcp://127.0.0.1:44062"
        why = "The Docker endpoint is bound but not listening in the isolated network namespace"
        yield run("inspect-daemon-refused", "docker.daemon_unavailable", "docker",
                  ["--host", location, "version"], [why], why)
    with socket.socket(socket.AF_UNIX) as bound:
        location = folder / "pending.sock"
        bound.bind(str(location))
        why = "An existing Unix socket has no listening container daemon"
        yield run("inspect-socket-refused", "docker.daemon_unavailable", "docker",
                  ["--host", f"unix://{location}", "version"], [why], why)
    for case, args, why in (
        ("bad-cache-boolean", ["run", "--mount", "type=volume,target=/inside,volume-nocopy=enforce", "local-only"],
         "The mount cache selector demands a Boolean"),
        ("bad-mount-read-only-token", ["run", "--mount", "type=bind,source=/tmp,target=/inside,ro=enabled", "local-only"],
         "The read-only setting is neither true nor false"),
        ("mount-unsupported-property", ["run", "--mount", "type=tmpfs,target=/inside,reporting-mode=inline", "local-only"],
         "The mount API has no requested reporting property"),
    ):
        yield run(case, "docker.mount_invalid", "docker", args, [why], why)
    folder, run = fixture("container-cli-and-registry-contracts", "containers")
    env = {"DOCKER_CONFIG": str(folder / "client")}
    for case, args, why in (
        ("port-printer-missing-target", ["port"], "The operation requires a named container"),
        ("lookup-missing-service", ["service", "inspect"], "Service inspection requires at least one operand"),
        ("unknown-node-flag", ["node", "ls", "--missing-fixture-property"], "The supplied client option is unsupported"),
        ("missing-build-context", ["build"], "Build requires a source context"),
        ("absent-Docker-context", ["--context", "fixture-context-not-added", "info"],
         "The client has no local context with the requested name"),
    ):
        yield run(case.lower(), UNKNOWN, "docker", args, [why], why, env=env)


def networking():
    _, run = fixture("network-origin-negotiation", "networking")

    class Origin(BaseHTTPRequestHandler):
        def do_GET(self):
            status = {
                "replica": 421,
                "preview": 407,
                "encoding": 431,
                "edition": 505,
                "dependency": 424,
            }.get(self.headers.get("X-Intention"))
            if status is None:
                self.send_response(204)
            else:
                self.send_response(status)
            self.end_headers()

        def log_message(self, *_args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 44061), Origin) as server:
        thread = Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            for case, status in (("replica", 421), ("preview", 407), ("encoding", 431),
                                 ("edition", 505), ("dependency", 424)):
                why = f"The fixed negotiation request maps to HTTP response status {status}"
                yield run(case, "network.http_error", "curl",
                          ["-fsS", "--max-time", "3", "-H", f"X-Intention: {case}", "http://127.0.0.1:44061/"],
                          [why], why)
        finally:
            server.shutdown()
            thread.join()

    _, run = fixture("network-local-client-configuration-contracts", "networking")
    for case, args, why in (
        ("bad-http-header-type", ["--haproxy-clientip", "not-an-address", "http://127.0.0.1"],
         "The connecting-address metadata is invalid before transport"),
        ("bad-local-bind-port", ["--local-port", "beyond-range", "http://127.0.0.1"],
         "The local port selector is not a numerical range"),
        ("bad-range-index", ["http://127.0.0.1/entry[alpha-beta]"], "The URI glob range is syntactically invalid"),
        ("negative-transfer-timeout", ["--max-time", "-9", "http://127.0.0.1"],
         "The client rejects a negative maximum transfer duration"),
        ("invalid-transfer-floor", ["--speed-limit", "unknown", "http://127.0.0.1"],
         "The minimum transfer rate must be a numerical value"),
    ):
        yield run(case, UNKNOWN, "curl", ["-fsS", *args], [why], why)


def hardware_security():
    folder, run = fixture("security-search-and-source-denials", "hardware_security")
    hidden = folder / "closed"
    hidden.mkdir(mode=0o700)
    write(hidden / "audit", "temporary record")
    write(hidden / "summary", "fixture state")
    hidden.chmod(0o600)
    for case, program, arguments, why in (
        ("cp-traversal-denied", "cp", ["closed/audit", "copy"],
         "The parent directory denies search permission"),
        ("python-traversal-denied", "python3", ["-I", "-S", "-c", 'open("closed/summary")'],
         "The parent directory denies search permission to the interpreter"),
        ("bash-redirection-denied", "bash", ["--noprofile", "--norc", "-c", ": < closed/audit"],
         "A command cannot open its redirection when search is denied"),
    ):
        checked = require(not os.access(hidden, os.X_OK), "The runner cannot traverse the fixture directory")
        yield run(case, "system.permission_denied", program, arguments, [checked, why], why)
    explicit = write(folder / "app-data", "data\n")
    explicit.chmod(0o400)
    for case, command_text, why in (
        ("bash-write-no-permission", 'printf x > app-data', "Owner write is disabled on the existing file"),
        ("bash-append-no-permission", 'printf x >> app-data', "Even append requires write access to the existing file"),
    ):
        checked = require(not os.access(explicit, os.W_OK), "The runner cannot write the fixture file")
        yield run(case, "system.permission_denied", "bash", ["--noprofile", "--norc", "-c", command_text],
                  [checked, why], why)
    folder, run = fixture("hardware-inventory-command-contracts", "hardware_security")
    write(folder / "app-data", "ordinary fixture text\n")
    for case, command_name, args, why in (
        ("bad-lscpu-picker", "lscpu", ["--extended=BUG_FIELD"], "Requested CPU field does not exist"),
        ("bad-device-firmware-view", "modinfo", ["--report-fixture-firmware"], "The module reader lacks this option"),
        ("bad-kernel-inventory-view", "uname", ["--inventory-metadata"], "The system identity reader lacks this option"),
        ("bad-file-metadata-view", "file", ["--publish-hardware-view", "app-data"], "The file classifier lacks this option"),
        ("bad-inventory-cpu-hierarchy", "lscpu", ["--hierarchic=fixture-mode"],
         "The hierarchy mode does not belong to the lscpu enumeration"),
    ):
        yield run(case, UNKNOWN, command_name, args, [why], why)


FIXTURES = (networking, python, git, node, package_managers, containers, filesystem,
            rust_build, systemd, shell, storage, hardware_security)
