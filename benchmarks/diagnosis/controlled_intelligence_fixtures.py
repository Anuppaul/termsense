"""Independent Linux execution families for the structured intelligence comparison."""

from functools import partial
import hashlib
import os
from pathlib import Path

from controlled_fixtures import (
    GIT_SETUP, ROOT, UNKNOWN, make_git_repo, require, run_case, setup, write,
)
from controlled_service_fixtures import local_http


def group(name, domain, split="validation"):
    family = "intelligence-" + name
    # Preserve descriptive provenance outside the diagnostic input. Interpreters
    # include absolute fixture paths in stack traces, so use opaque scratch names.
    key = hashlib.sha256(family.encode("ascii")).hexdigest()[:12]
    ROOT.mkdir(mode=0o700, exist_ok=True)
    folder = ROOT / ("workspace-" + key)
    folder.mkdir(mode=0o700)
    return folder, partial(run_case, family, split, domain, cwd=folder)


def script_rows(name, domain, label, program, scripts, *, split="validation"):
    folder, run = group(name, domain, split)
    for index, script in enumerate(scripts):
        filename = write(folder / f"case-{index}", script + "\n")
        args = {"python3": ["-I", "-S"], "node": [], "bash": ["--noprofile", "--norc"],
                "rustc": ["--crate-name", "fixture", "--edition=2021", "--emit=metadata"]}[program]
        condition = require(filename.read_text() == script + "\n",
                            "The disposable source file contains the exact authored operation")
        yield run(str(index), label, program, [*args, filename.name], [condition, script],
                  f"Failure arises from the checked operation in the {name} family.")


def python():
    yield from script_rows("python-value-conversion", "python", "python.value_error", "python3", (
        'bytes([256])', 'range(0, 12, 0)', 'complex("x+y")',
        'import datetime; datetime.date(2020, 2, 30)',
        'import math; math.sqrt(-1)', '[1, 2].index(3)',
    ))
    yield from script_rows("python-application-invariant", "python", UNKNOWN, "python3", (
        'assert sum([1, 2, 3]) == 9, "invoice total mismatch"',
        'assert {"active": 1}.get("archived") is not None, "missing archive state"',
        'try:\n    import local_fixture_missing\nexcept ImportError:\n    import traceback; traceback.print_exc()\nassert False, "job owner does not match"',
        'assert len(set([1, 1])) == 2, "duplicate identifier"',
        'assert (0 <= -1 < 6), "coordinate outside board"',
    ))


def git():
    folder, run = group("git-checkout-would-overwrite", "git")
    make_git_repo(folder)
    for path in ("report.txt", "manifest.ini", "layout.cfg", "assets.csv", "schema.sql", "workflow.yaml"):
        write(folder / path, "base\n")
        setup("git", ["add", path], folder)
    setup("git", ["commit", "-qm", "record fixtures"], folder, GIT_SETUP)
    setup("git", ["checkout", "-qb", "fixture-target"], folder)
    paths = ("report.txt", "manifest.ini", "layout.cfg", "assets.csv", "schema.sql", "workflow.yaml")
    for path in paths:
        write(folder / path, "target\n")
    setup("git", ["commit", "-qam", "modify targets"], folder, GIT_SETUP)
    setup("git", ["checkout", "-q", "fixture-main"], folder)
    for path in paths:
        write(folder / path, "uncommitted edits\n")
        condition = setup("git", ["status", "--porcelain", "--", path], folder)
        yield run(path, "git.dirty_worktree", "git", ["checkout", "fixture-target"],
                  [require(condition.startswith(b" M "), "Git sees a tracked unstaged edit"),
                   require(setup("git", ["show", f"fixture-target:{path}"], folder) == b"target\n",
                           "Target branch owns a different tracked copy")],
                  "The guarded checkout would discard edits to a tracked file.")
        setup("git", ["restore", "--", path], folder)

    folder, run = group("git-distinct-transport-and-object-errors", "git")
    make_git_repo(folder)
    unborn = folder / "unborn"
    unborn.mkdir()
    setup("git", ["init", "-q", "--template="], unborn)
    for name, args, why in (
        ("bad-object-format", ["hash-object", "-t", "blob-invented", "--stdin"],
         "The supplied Git object type is outside Git's object model"),
        ("unsupported-scheme", ["ls-remote", "unsupported-fixture-protocol://loopback.invalid/data"],
         "The sandbox has no Git helper for the supplied URL scheme"),
        ("unborn-repository", ["-C", str(unborn), "log"],
         "A repository exists, but its branch has never been committed"),
        ("corrupt-bundle", ["bundle", "verify", "local-invalid-bundle"],
         "The local file contains ordinary text and no bundle header"),
        ("failed-directory-change", ["-C", "absent-git-directory", "status"],
         "The Git global working directory does not exist"),
    ):
        write(folder / "local-invalid-bundle", "plain application file")
        yield run(name, UNKNOWN, "git", args, [why], why)


def node():
    yield from script_rows("node-callback-contracts", "nodejs", "node.type_error", "node", (
        'Array.from([1, 2], 89)',
        'Object.keys(null)',
        'Object.setPrototypeOf({}, 3)',
        'new Set(20)',
        'String.prototype.startsWith.call(null, "prefix")',
        'Promise.resolve().then(() => { new Intl.DateTimeFormat().formatRange() })',
    ))
    yield from script_rows("node-distinct-application-errors", "nodejs", UNKNOWN, "node", (
        'const x = Buffer.from("abc"); x.writeUInt8(400)',
        'require("node:assert").strictEqual("invoice A", "invoice B")',
        'throw new Error("job transition rejected in queued state")',
        'const values = new Set(["writer"]); require("node:assert").ok(values.has("reader"))',
        'new Array(-8)',
    ))


def filesystem():
    folder, run = group("filesystem-read-through-symbolic-chains", "filesystem")
    for index in range(6):
        first = folder / f"alias-{index}"
        second = folder / f"redirect-{index}"
        first.symlink_to(second.name)
        second.symlink_to(first.name)
        verified = require(first.readlink() == Path(second.name) and second.readlink() == Path(first.name),
                           "Two independent symbolic links form a closed loop")
        tool = "cat" if index % 2 == 0 else "stat"
        arguments = [first.name] if tool == "cat" else ["-L", first.name]
        yield run(str(index), "filesystem.symlink_loop", tool, arguments, [verified],
                  "Resolving the source path traverses a symbolic link cycle.")
    folder, run = group("filesystem-destination-contracts", "filesystem")
    write(folder / "source", "content\n")
    (folder / "tree").mkdir()
    write(folder / "tree" / "entry", "content\n")
    for name, tool, args, why in (
        ("source-and-target-same", "cp", ["source", "source"],
         "Both operands resolve to the identical inode"),
        ("directory-copy-without-recursion", "cp", ["tree", "copy"],
         "Source is a directory with a checked member and recursive copying was omitted"),
        ("directory-nonempty", "rmdir", ["tree"], "Target directory contains a verified entry"),
        ("missing-reference-link", "readlink", ["--canonicalize-existing", "unavailable-source", "--verbose"],
         "Reference cannot be canonicalized because its target is absent"),
        ("read-file-as-link", "readlink", ["--verbose", "source"],
         "An ordinary file path is passed to readlink without canonicalization options"),
    ):
        yield run(name, UNKNOWN, tool, args, [why], why)


def rust_build():
    yield from script_rows("rust-call-return-shape", "rust_build", "rust.type_mismatch", "rustc", (
        'fn main(){ fn deliver(a: &[u8]) {} deliver("name"); }',
        'fn main(){ let selected: u16 = 12_u64; }',
        'fn main(){ fn completed() -> usize { "state" } }',
        'fn main(){ let active: bool = Some(true); }',
        'fn main(){ let items: Vec<u64> = [1_u64, 2]; }',
        'fn main(){ let _: (u8, u8) = (1_u8, "name"); }',
    ))
    yield from script_rows("rust-distinct-grammar-and-ownership", "rust_build", UNKNOWN, "rustc", (
        'fn main(){ let _ = missing_local_value; }',
        'fn main(){ let pipeline = String::from("state"); drop(pipeline); drop(pipeline); }',
        'fn main(){ let n = 1; n = 2; }',
        'fn main(){ fn convert(value: i32) {} convert(); }',
        'fn main(){ true.no_such_method(); }',
    ))
    yield from script_rows("rust-independent-simultaneous-failures", "rust_build", UNKNOWN, "rustc", (
        'use std::nonexistent_fixture_item; fn main(){ let _: u8 = "incompatible"; }',
    ))


def shell():
    yield from script_rows("bash-nounset-structured-expansion", "shell", "shell.expansion_error", "bash", (
        'set -u; printf "%s" "$missing_fixture_setting"',
        'set -u; shift 0; printf "%s" "$2"',
        'set -u; declare -a records=(); printf "%s" "${records[10]}"',
        'set -u; declare -A meta=(); printf "%s" "${meta[project]}"',
        'set -u; function read_fixture() { printf "%s" "$unset_internal"; }; read_fixture',
        'set -u; printf "%s" "${!unset_pointer_name}"',
    ))
    yield from script_rows("bash-distinct-runtime-conditions", "shell", UNKNOWN, "bash", (
        'readonly locked_value=one; locked_value=two',
        'printf -v answer "%d" not_an_integer',
        'trap true FIXTURE_NOT_A_SIGNAL',
        'ulimit -n not_a_limit',
        'exec 8<&90',
    ))


def storage():
    folder, run = group("storage-device-absent-in-inventory", "storage")
    for name in ("volume", "partition", "archive", "workspace", "database", "backup"):
        target = folder / name
        yield run(name, "storage.device_missing", "lsblk", [str(target)],
                  [require(not target.exists(), "Checked that the fixture device pathname is absent")],
                  "The requested device has no node in the isolated filesystem.")
    folder, run = group("storage-input-and-inventory-contracts", "storage")
    target = write(folder / "ordinary-text", "filesystem metadata is absent")
    for name, tool, args, why in (
        ("bad-dd-count", "dd", ["count=-1"], "Transfer count is negative"),
        ("bad-dd-conversion", "dd", ["conv=not_a_conversion"], "Transfer conversion is unsupported"),
        ("blkid-invalid-option", "blkid", ["--unsupported-fixture-probe"], "Probe option is unsupported"),
        ("lsblk-invalid-size", "lsblk", ["--sort", "NO_SUCH_COLUMN"], "Inventory column is unsupported"),
        ("mount-regular-file-format", "findmnt", ["--tab-file", str(target), "--output", "NO_COLUMN"],
         "Output column is unsupported for the fixture table reader"),
    ):
        yield run(name, UNKNOWN, tool, args, [why], why)


def hardware_security():
    folder, run = group("security-restricted-source-file", "hardware_security")
    for name in ("config", "credential-stub", "results", "document", "metadata", "record"):
        source = write(folder / name, "temporary fixture content")
        source.chmod(0)
        verified = require(not os.access(source, os.R_OK), "Checked access is denied for the fixture UID")
        yield run(name, "system.permission_denied", "cp", [name, f"copy-{name}"],
                  [verified], "The source inode denies read access to the invoking process.")
    folder, run = group("hardware-inventory-and-certificate-contracts", "hardware_security")
    write(folder / "plain", "application note, no certificates")
    for name, tool, args, why in (
        ("inventory-sort", "lscpu", ["--parse=NO_SUCH_CPU_PROPERTY"], "CPU field is unsupported"),
        ("module-query-invalid", "modinfo", ["--invalid-fixture-option"], "Metadata option is unsupported"),
        ("ca-file-invalid", "openssl", ["x509", "-in", "plain", "-noout"], "Local file has no X.509 encoding"),
        ("invalid-certificate-oid", "openssl", ["asn1parse", "-in", "plain"], "Local file contains ordinary text and no ASN.1 input"),
        ("unknown-version-command", "openssl", ["fixture-version"], "OpenSSL subcommand does not exist"),
    ):
        yield run(name, UNKNOWN, tool, args, [why], why)


def networking():
    _, run = group("network-offline-http-application-status", "networking")
    # Exercise different origin-side application failures over a loopback-only service.
    applications = {409: "resource changed", 411: "length required", 414: "path too long",
                    416: "range outside resource", 451: "resource restricted", 507: "origin storage full"}
    responses = {f"/fixture/{code}": (code, [], value.encode()) for code, value in applications.items()}
    with local_http(responses) as port:
        for code, meaning in applications.items():
            url = f"http://127.0.0.1:{port}/fixture/{code}"
            yield run(str(code), "network.http_error", "curl", ["-fsS", "--max-time", "3", url],
                      [f"Checked local service routes this URI to HTTP {code}: {meaning}"],
                      "The loopback server returned an application-level HTTP error.")
    _, run = group("network-offline-protocol-contracts", "networking")
    for name, args, why in (
        ("unavailable-scheme", ["gopher-fixture://127.0.0.1"], "The scheme is unsupported"),
        ("invalid-port", ["http://127.0.0.1:99999/"], "Port is outside the TCP range"),
        ("malformed-host", ["http://[]:7777/"], "Empty IPv6 address literal is invalid"),
        ("invalid-glob", ["http://127.0.0.1/{unfinished"], "URL glob syntax has an unmatched brace"),
        ("absent-file-transfer", ["file:///tmp/term-fixture-nonexistent-network"],
         "Local transfer target is absent and the failure is outside the network taxonomy"),
    ):
        yield run(name, UNKNOWN, "curl", ["-fsS", "--max-time", "2", *args], [why], why)


def package_managers():
    folder, run = group("package-offline-archive-members", "package_managers")
    for size in (63, 127, 251, 509, 1021, 2043):
        path = folder / f"archive-{size}.deb"
        # The archive is long enough to start dpkg member parsing and ends before its declared member.
        path.write_bytes(b"!<arch>\n" + f'{"debian-binary":<16}{0:<12}{0:<6}{0:<6}{100644:<8}{size:<10}`\n'.encode() + b"2.")
        verified = require(path.stat().st_size == 70 and size > 2,
                           "Checked ar member metadata declares more data than the local file contains")
        yield run(str(size), "dpkg.package_corrupt", "dpkg-deb", ["--info", path.name],
                  [verified], "The locally generated Debian archive is truncated.")
    folder, run = group("package-query-format-and-inventory", "package_managers")
    for name, args, why in (
        ("uninstalled-query", ["--status", "termsense-fixture-package-missing"], "Package is absent from dpkg inventory"),
        ("invalid-package-name", ["--status", "invalid_pack@"], "Package name syntax is invalid"),
        ("invalid-list-pattern", ["--search", "/fixture/package/no-owner"], "No package owns the fixture path"),
        ("bad-selector", ["--verify", "termsense-fixture-verification-target"], "Verification input is not installed"),
        ("unsupported-query-mode", ["--list", "--status"], "Two incompatible query actions were requested"),
    ):
        yield run(name, UNKNOWN, "dpkg", args, [why], why)


def containers():
    folder, run = group("container-client-socket-is-regular-file", "containers")
    socket_path = write(folder / "not-a-socket", "configuration marker")
    verified = require(socket_path.is_file() and not socket_path.is_socket(),
                       "Fixture endpoint exists as ordinary data and cannot accept Unix-domain connections")
    for name, args in (
        ("list", ["ps"]), ("inspect", ["inspect", "local-fixture-service"]),
        ("version", ["version"]),
    ):
        yield run(name, "docker.daemon_unavailable", "docker", ["--host", f"unix://{socket_path}", *args],
                  [verified], "Docker CLI cannot establish a daemon connection to a regular file.")
    _, run = group("container-bind-validated-before-launch", "containers")
    for name, mount, why in (
        ("bad-readonly-setting", "type=bind,src=/tmp,dst=/lab,ro=not-boolean", "Read-only property requires a Boolean"),
        ("bad-volume-nocopy-setting", "type=volume,dst=/lab,volume-nocopy=unknown", "Volume copy option requires a Boolean"),
        ("bind-property-is-missing", "type=bind,dst=/lab,bind-propagation=private,nonkey", "Mount properties require valid key syntax"),
    ):
        yield run(name, "docker.mount_invalid", "docker",
                  ["run", "--mount", mount, "fixture-local"], [why], why)
    _, run = group("container-client-validation-contracts", "containers")
    for name, args, why in (
        ("history-missing-image", ["history"], "History requires one image argument"),
        ("rename-missing-new-name", ["rename", "fixture-current"], "Rename requires two arguments"),
        ("network-bad-format", ["network", "ls", "--invalid-fixture-column"], "Unsupported CLI option"),
        ("volume-missing-name", ["volume", "inspect"], "Inspect requires a volume argument"),
        ("run-env-validation", ["run", "--env", "=invalid", "fixture-local"], "Environment key is empty"),
        ("invalid-platform", ["system", "--wrong-platform-option"], "Unsupported system CLI option"),
        ("image-missing-operands", ["image", "tag", "only-one-tag"], "Tag requires source and destination"),
    ):
        yield run(name, UNKNOWN, "docker", args, [why], why)


def systemd():
    folder, run = group("systemd-dangling-unit-installation", "systemd")
    system = folder / "etc" / "systemd" / "system"
    system.mkdir(parents=True)
    target = "absent-backing-unit.service"
    for name in ("scheduler", "archive", "billing", "autotest", "indexer", "reconcile"):
        entry = system / f"{name}.service"
        entry.symlink_to(target)
        verified = require(entry.readlink() == Path(target) and not (system / target).exists(),
                           "The offline root has a dangling alias and no backing unit")
        yield run(name, "systemd.unit_missing", "systemctl",
                  [f"--root={folder}", "enable", entry.name], [verified],
                  "Resolving the unit alias fails because its backing unit file is absent.")
    _, run = group("systemd-distinct-selector-contracts", "systemd")
    for name, args, why in (
        ("bad-global-value", ["--signal=FIXTURE_123", "kill", "local.service"], "Signal name is invalid before contacting a daemon"),
        ("bad-property-name", ["--root=/tmp", "set-property", "local.service", "value"], "Offline root cannot apply runtime properties"),
        ("unknown-properties-mode", ["--root=/tmp", "set-environment", "SOME_VALUE=x"],
         "Offline root cannot update manager environment"),
        ("bad-output", ["--output=bad-fixture-format", "list-unit-files"], "Output format is not a supported representation"),
        ("invalid-preset-mode", ["--root=/tmp", "--preset-mode=fixture-invalid", "preset-all"], "Preset mode is outside the supported mode enumeration"),
    ):
        yield run(name, UNKNOWN, "systemctl", args, [why], why)


FIXTURES = (networking, python, git, node, package_managers, containers, filesystem, rust_build,
            systemd, shell, storage, hardware_security)
