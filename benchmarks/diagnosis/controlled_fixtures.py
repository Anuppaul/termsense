"""Controlled Linux execution fixtures. Labels describe checked conditions."""

import functools
import os
import shutil
import stat
import subprocess
from pathlib import Path

UNKNOWN = "__unknown__"
ROOT = Path("/tmp/termsense-fixtures")
ENV = {
    **os.environ, "LC_ALL": "C", "LANG": "C", "TZ": "UTC", "NO_COLOR": "1",
    "CARGO_NET_OFFLINE": "true", "GIT_CONFIG_NOSYSTEM": "1",
    "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_TERMINAL_PROMPT": "0",
    "RUST_BACKTRACE": "0",
}
NAMES = ("reports", "state", "export", "inputs", "partial", "staged", "config", "ledger")


def require(condition, message):
    if not condition:
        raise ValueError(message)
    return message


def command(program, arguments, *, cwd=None, env=None):
    return subprocess.run(
        [program, *map(str, arguments)], cwd=cwd, env={**ENV, **(env or {})},
        stdin=subprocess.DEVNULL, capture_output=True, timeout=10,
    )


@functools.lru_cache(maxsize=None)
def version(executable):
    result = command(executable, ["version" if Path(executable).name == "openssl" else "--version"])
    output = result.stdout or result.stderr
    require(result.returncode == 0 and bool(output.strip()), f"Cannot find version of {executable}")
    return output.decode("ascii", "backslashreplace").splitlines()[0]


def run_case(group, split, domain, case, expected, program, arguments, preconditions,
             justification, *, cwd=None, env=None):
    require(bool(preconditions) and all(isinstance(p, str) and p for p in preconditions),
            f"Missing checked preconditions for {group}/{case}")
    executable = shutil.which(program)
    require(executable, f"Missing executable: {program}")
    arguments = list(map(str, arguments))
    result = command(executable, arguments, cwd=cwd, env=env)
    stderr = result.stderr.decode("utf-8", "strict")
    require(1 <= result.returncode <= 128 and bool(stderr.strip()),
            f"Ineligible process result {group}/{case}: {result.returncode}, {stderr!r}")
    return {
        "case_id": f"{group}.{case}", "group": group, "domain": domain, "split": split,
        "expected": expected, "program": program, "executable": executable, "arguments": arguments,
        "cwd": str(Path.cwd() if cwd is None else cwd),
        "executable_version": version(executable), "preconditions": preconditions,
        "justification": justification, "exit_status": result.returncode, "stderr": stderr,
    }


def fixture_group(group, split, domain):
    ROOT.mkdir(mode=0o700, exist_ok=True)
    folder = ROOT / group
    folder.mkdir(mode=0o700)
    return folder, functools.partial(run_case, group, split, domain, cwd=folder)


def write(path, body):
    path.write_text(body, encoding="ascii")
    return path


def setup(program, arguments, cwd, env=None):
    result = command(program, arguments, cwd=cwd, env=env)
    require(result.returncode == 0, f"Setup failed: {program} {arguments}: {result.stderr!r}")
    return result.stdout


def python_cases():
    folder, run = fixture_group("python-empty-import-path", "train", "python")
    for name in NAMES:
        module = f"fixture_{name}"
        check = command("python3", ["-I", "-S", "-c",
                        f"import importlib.util; assert importlib.util.find_spec({module!r}) is None"], cwd=folder)
        yield run(name, "python.module_missing", "python3", ["-I", "-S", "-c", f"import {module}"],
                  [require(check.returncode == 0, f"Isolated Python cannot resolve {module}.")],
                  "The isolated Python module resolver independently found no module by this name.")
    folder, run = fixture_group("python-parser-invalid-source", "calibration", "python")
    bodies = (
        "if True\n    print(4)\n", "settings = [1, 2\n", "label = 'example\n", "value =\n",
        "def output(1):\n    pass\n", "class = 3\n", "x, *y, *z = [1, 2, 3]\n",
        "match True:\n    case if:\n        pass\n",
    )
    for name, body in zip(NAMES, bodies, strict=True):
        path = write(folder / f"{name}.py", body)
        yield run(name, "python.syntax_error", "python3", ["-I", path.name],
                  [require(path.read_text() == body, "Verified exact authored invalid Python source.")],
                  "The fixture contains a known invalid Python grammar construct.")
    _, run = fixture_group("python-runtime-incompatible-types", "validation", "python")
    operations = ("{}[[]]", "'text'[1.5]", "{} < {}", "(7)()", "2 + 'a'",
                  "list(4)", "len(None)", "' '.join([2])")
    for name, operation in zip(NAMES, operations, strict=True):
        yield run(name, "python.type_error", "python3", ["-I", "-S", "-c", operation],
                  ["The exact isolated operation uses literals of known built-in operand types."],
                  "Python rejects the specified built-in operation or argument types.")


def script_cases(domain, program, suites):
    for split, group, expected, snippets in suites:
        folder, run = fixture_group(group, split, domain)
        for index, snippet in enumerate(snippets):
            if program == "python3":
                args = ["-I", "-S", "-c", snippet]
                checked = "The isolated interpreter uses the literal operation in the recorded arguments."
            else:
                rust = program == "rustc"
                path = write(folder / f"case_{index}.{'rs' if rust else 'bash'}",
                             f"fn main() {{\n{snippet}\n}}\n" if rust else snippet + "\n")
                if rust:
                    args = ["--edition=2021", "--emit=metadata", path.name]
                else:
                    args = ["--noprofile", "--norc", *(["-n"] if expected == "shell.syntax_error" else []),
                            path.name]
                checked = require(snippet in path.read_text(),
                                  "The isolated source file contains the specified fixture operation.")
            yield run(str(index), expected, program, args, [checked],
                      f"The execution condition is {group.replace('-', ' ')}.")


def python_unknowns():
    yield from script_cases("python", "python3", (
        ("train", "python-name-resolution", UNKNOWN, (
            "unused_result = output_count", "def f():\n print(x)\n x=1\nf()", "dict().totals",
            "(0, 1).append(2)", "(1.2).keys()", "def f():\n x += 1\nf()", "object().report",
            "ValueError().exit_status")),
        ("calibration", "python-lookup-bounds", UNKNOWN, (
            "{'total': 1}['partial']", "[0][3]", "()[0]", "'x'[4]", "b'v'[2]", "{}.pop('absent')",
            "{'state': {}}['state']['ready']", "[].pop()")),
        ("validation", "python-arithmetic-state", UNKNOWN, (
            "0 / 0", "11 % 0", "5 // 0", "0.0 ** -1.0", "float(10**400)",
            "float(3) // 0.0", "(1+2j) / 0j", "import math; math.exp(1000)")),
    ))


GIT_SETUP = {"GIT_AUTHOR_NAME": "Fixture", "GIT_AUTHOR_EMAIL": "fixture@example.invalid",
             "GIT_COMMITTER_NAME": "Fixture", "GIT_COMMITTER_EMAIL": "fixture@example.invalid"}


def make_git_repo(folder):
    setup("git", ["init", "-q", "-b", "fixture-main", "--template="], folder)
    write(folder / "base.txt", "base\n")
    setup("git", ["add", "base.txt"], folder)
    setup("git", ["commit", "-qm", "fixture seed"], folder, GIT_SETUP)
    return require(bool(setup("git", ["rev-parse", "--verify", "HEAD"], folder).strip()),
                   "Git independently verified a valid base commit.")


def git_cases():
    folder, run = fixture_group("git-outside-repository", "train", "git")
    verified = require(not any((p / ".git").exists() for p in (folder, *folder.parents)),
                       "The working directory and all ancestors have no Git repository marker.")
    yield run("status", "git.repository_missing", "git", ["status"], [verified],
              "Status requires a worktree, which is absent in every ancestor.")
    folder, run = fixture_group("git-unconfigured-tracking", "calibration", "git")
    initial = make_git_repo(folder)
    for branch in NAMES:
        setup("git", ["checkout", "-qb", branch], folder)
        no_remote = setup("git", ["remote"], folder) == b""
        upstream = command("git", ["config", "--get", f"branch.{branch}.remote"], cwd=folder)
        yield run(branch, "git.upstream_missing", "git", ["pull", "--ff-only"],
                  [initial, require(no_remote and upstream.returncode == 1,
                                    f"Branch {branch} has no remote or upstream configuration.")],
                  "The checked local branch has no upstream and pull cannot resolve a remote ref.")
    folder, run = fixture_group("git-unresolvable-named-reference", "validation", "git")
    initial = make_git_repo(folder)
    steps = (
        ["checkout", "refs/heads/unavailable-checkout"], ["show", "refs/heads/unavailable-history"],
        ["cat-file", "-t", "refs/tags/unavailable-artifact"], ["log", "refs/tags/unavailable-log", "--"],
        ["merge-base", "HEAD", "refs/heads/unavailable-merge"],
        ["show", "refs/heads/unavailable-path:base.txt"], ["diff", "refs/heads/unavailable-diff", "--"],
        ["branch", "new-fixture-branch", "refs/heads/absent-start"],
    )
    for name, args in zip(NAMES, steps, strict=True):
        ref = next(a.split(":", 1)[0] for a in args if a.startswith("refs/"))
        check = command("git", ["show-ref", "--verify", "--quiet", ref], cwd=folder)
        yield run(name, "git.reference_missing", "git", args,
                  [initial, require(check.returncode == 1, f"No object is named by {ref}.")],
                  "The command requires a specific ref absent from the otherwise valid repository.")


def git_unknowns():
    for split, group in (("train", "git-command-option-contract"),
                         ("calibration", "git-absent-add-pathspec"),
                         ("validation", "git-invalid-config-key")):
        folder, run = fixture_group(group, split, "git")
        initial = make_git_repo(folder)
        for name in NAMES:
            if split == "train":
                args = [f"fixture-unsupported-{name}"]
                checks = [initial]
            elif split == "calibration":
                args = ["add", "--", name]
                checks = [initial, require(not (folder / name).exists(), f"Absent argument path {name}.")]
            else:
                args = ["config", "--local", name, "enabled"]
                checks = [initial, require("." not in name, "Key lacks a section separator.")]
            yield run(name, UNKNOWN, "git", args, checks,
                      "The failed Git command usage has no dedicated supported diagnostic category.")


def apt_configuration(folder):
    parts = folder / "fixture-conf.d"
    parts.mkdir()
    main = write(folder / "fixture-main.conf", "")
    conf = write(folder / "fixture-apt.conf",
                 f'Dir::Etc::Parts "{parts}";\nDir::Etc::main "{main}";\n')
    env = {"APT_CONFIG": str(conf)}
    effective = setup("apt-config", ["dump"], folder, env)
    checked = require(str(parts).encode() in effective and b"APT::Update::Post-Invoke" not in effective,
                      "Verified Apt uses a fixture-local configuration without update hooks.")
    return env, checked


def package_cases():
    folder, run = fixture_group("apt-local-index-missing-package", "train", "package_managers")
    lists = folder / "lists"
    lists.mkdir()
    sources = folder / "sources.d"
    sources.mkdir()
    source = write(folder / "empty.list", "")
    env, apt_checked = apt_configuration(folder)
    options = ["-o", f"Dir::State::Lists={lists}", "-o", f"Dir::Etc::sourcelist={source}",
               "-o", f"Dir::Etc::sourceparts={sources}"]
    for token in NAMES:
        name = f"termsense-fixture-{token}"
        checks = [apt_checked, require(not list(lists.iterdir()), "Apt's isolated package index directory is empty."),
                  require(not source.read_bytes() and not list(sources.iterdir()), "Apt has no source entries.")]
        yield run(token, "apt.package_unavailable", "apt-get",
                  [*options, "--simulate", "install", name], checks,
                  "An offline simulation cannot resolve the named package from the empty metadata index.", env=env)
    folder, run = fixture_group("apt-file-repo-without-release", "calibration", "package_managers")
    env, apt_checked = apt_configuration(folder)
    for name in NAMES:
        root = folder / name
        root.mkdir()
        lists = root / "lists"
        lists.mkdir()
        source = write(root / "source.list", f"deb file:{root / 'repo'} stable main\n")
        (root / "repo").mkdir()
        parts = root / "sources.d"
        parts.mkdir()
        args = ["-o", f"Dir::State::Lists={lists}", "-o", f"Dir::Etc::sourcelist={source}",
                "-o", f"Dir::Etc::sourceparts={parts}",
                "-o", "Debug::NoLocking=true", "-o", "APT::Get::List-Cleanup=false", "update"]
        yield run(name, "apt.repository_metadata", "apt-get", args,
                  [apt_checked, require(not list((root / "repo").iterdir()) and not list(parts.iterdir()),
                           "The only configured repository is a local empty directory.")],
                  "The configured file repository cannot supply signed Release metadata.", env=env)
    folder, run = fixture_group("debian-invalid-package-archive", "validation", "package_managers")
    contents = (b"", b"not an archive\n", b"x\x00", b"!<arch>\n",
                b"PK\x03\x04", b"\x1f\x8b", b"\x7fELF", b"debian-binary\n")
    for name, content in zip(NAMES, contents, strict=True):
        path = folder / f"package-{name}.deb"
        path.write_bytes(content)
        yield run(name, "dpkg.package_corrupt", "dpkg-deb", ["--info", path.name],
                  [require(path.is_file() and path.read_bytes() == content,
                           "The file contains deliberately malformed package archive bytes.")],
                  "The observed bytes do not encode the required Debian package archive.")


def package_unknowns():
    for split, name, program, template in (
        ("train", "dpkg-deb-unknown-option", "dpkg-deb", "--fixture-option-{}"),
        ("calibration", "apt-unknown-subcommand", "apt-get", "fixture-subcommand-{}"),
        ("validation", "dpkg-invalid-query-option", "dpkg", "--fixture-query-{}"),
    ):
        _, run = fixture_group(name, split, "package_managers")
        for token in NAMES:
            yield run(token, UNKNOWN, program, [template.format(token)],
                      ["The reviewed executable interface has no option or subcommand of this name."],
                      "The utility rejects an unsupported CLI request outside the diagnostic catalog.")


def filesystem_cases():
    for split, group, expected, program in (
        ("train", "filesystem-absent-file", "filesystem.path_missing", "cat"),
        ("calibration", "filesystem-file-used-as-parent", "filesystem.not_directory", "stat"),
        ("validation", "filesystem-target-exists", "filesystem.already_exists", "mkdir"),
    ):
        folder, run = fixture_group(group, split, "filesystem")
        for name in NAMES:
            path = folder / name
            if program == "cat":
                args = [name]
                checked = require(not path.exists(), f"{path} does not exist.")
                why = "A file read needs a path whose final component exists."
            elif program == "stat":
                write(path, "fixture regular file\n")
                args = [f"{name}/child"]
                checked = require(path.is_file(), f"Ancestor {path} is a regular file.")
                why = "A regular file cannot serve as a directory ancestor."
            else:
                path.mkdir()
                args = [name]
                checked = require(path.is_dir(), f"Target {path} already exists as a directory.")
                why = "Plain mkdir requires a path with no existing directory."
            yield run(name, expected, program, args, [checked], why)


def filesystem_unknowns():
    for split, group, program in (
        ("train", "filesystem-nonempty-directory", "rmdir"),
        ("calibration", "filesystem-not-symlink", "readlink"),
        ("validation", "filesystem-directory-unlink", "rm"),
    ):
        folder, run = fixture_group(group, split, "filesystem")
        for name in NAMES:
            path = folder / name
            if program == "rmdir":
                path.mkdir()
                write(path / "kept.txt", "kept\n")
                observed = require(path.is_dir() and bool(list(path.iterdir())),
                                   "Target directory contains a regular file.")
                args = [name]
                why = "rmdir refuses a directory that still contains entries."
            elif program == "readlink":
                write(path, "regular file\n")
                observed = require(path.is_file() and not path.is_symlink(),
                                   "Target is a regular file and has no symbolic link inode.")
                args = ["-v", "--", name]
                why = "The existing inode has no symbolic link target."
            else:
                path.mkdir()
                observed = require(path.is_dir(), "Target is a directory and recursive removal is absent.")
                args = ["--", name]
                why = "The command's nonrecursive unlink mode refuses directory operands."
            yield run(name, UNKNOWN, program, args, [observed], why)


def rust_cases():
    yield from script_cases("rust_build", "rustc", (
        ("train", "rust-mismatched-types", "rust.type_mismatch", (
            'let _: u8 = "value";', 'let _: bool = 2usize;', 'let _: &str = 8u8;',
            'let _: [i32; 2] = [1, 2, 3];', 'let _: () = 8;',
            'fn inner() -> bool { 9 } let _ = inner();',
            'let _: Option<i64> = Ok::<i64, i64>(3);', 'let mut v = vec![1]; v.push("next");')),
        ("calibration", "rust-unresolved-import-source", "rust.unresolved_import", (
            "use missing_module::Node;", "use std::fs::ArchiveHandle;", "use std::io::metrics;",
            "use crate::calibration::absent;", "use core::ops::InputRange;", "use std::time::ClockMonotonic;",
            "use crate::run_report;", "use std::net::VirtualInterface;")),
        ("validation", "rust-borrow-incompatible-aliases", "rust.borrow_conflict", (
            'let mut v=vec![1]; let a=&mut v; let b=&mut v; println!("{a:?}{b:?}");',
            'let mut s=String::from("hello"); let a=&s; let b=&mut s; println!("{a}{b}");',
            'let mut a=[0,1]; let x=&mut a[0]; let y=&mut a[1]; println!("{x}{y}");',
            'let mut v=vec![0]; let r=&v[0]; v.push(1); println!("{r}");',
            'let mut m=std::collections::BTreeMap::from([(1,2)]); let r=m.get(&1); m.insert(3,4); println!("{r:?}");',
            'let mut v=(1,2); let r=&v; v.1+=1; println!("{r:?}");',
            'let mut v=vec![1,2]; let mut i=v.iter(); v.clear(); println!("{:?}", i.next());',
            'let mut n=0; let mut r=|| { n+=1; }; println!("{n}"); r();')),
    ))


def rust_unknowns():
    yield from script_cases("rust_build", "rustc", (
        ("train", "rust-non-exhaustive-pattern", UNKNOWN, (
            "let b = true; match b { false => () }", "let x = Some(1); match x { Some(_) => () }",
            "let x: Result<u8,u8> = Ok(1); match x { Ok(_) => () }", "let x = 1u8; match x { 5..=20 => () }",
            "let x = (true,true); match x { (true,false) => () }",
            "let x = b'C'; match x { b'A' | b'B' => () }", "let x = 'a'; match x { 'a' => () }",
            "enum E { A, B, C } let x = E::A; match x { E::A => () }")),
        ("calibration", "rust-literal-out-of-range", UNKNOWN, (
            "let _ = 300u8;", "let _ = 130i8;", "let _ = -130i8;", "let _ = 66000u16;",
            "let _ = 33000i16;", "let _ = -33000i16;", "let _ = 5000000000u32;", "let _ = 3000000000i32;")),
        ("validation", "rust-invalid-const-evaluation", UNKNOWN, (
            "const N: i32 = 1/0; let _ = N;", "const N: i32 = 4%0; let _ = N;",
            "const N: i8 = 120+20; let _ = N;", "const N: u8 = 128*2; let _ = N;",
            "const N: u8 = 1<<8; let _ = N;", "const N: u8 = [1][2]; let _ = N;",
            "const N: u8 = 0-1; let _ = N;", "const N: u8 = 2u8.pow(10); let _ = N;")),
    ))


def shell_cases():
    folder, run = fixture_group("shell-absent-command", "train", "shell")
    for name in NAMES:
        tool = f"fixture_{name}"
        yield run(name, "shell.command_not_found", "bash", ["--noprofile", "--norc", "-c", tool],
                  [require(shutil.which(tool) is None, f"{tool} is absent from the fixture PATH.")],
                  "The shell cannot resolve this command in its isolated execution environment.")
    yield from script_cases("shell", "bash", (
        ("calibration", "shell-grammar", "shell.syntax_error", (
            "if true; echo ok; fi", "for one in a b; echo x; done", "echo (", "echo a | | cat",
            "case x in y) echo y;", "{ echo x;", "do echo x;", "echo hi < > name")),
        ("validation", "shell-invalid-identifier", "shell.invalid_identifier", (
            "export 7path=value", "readonly bad-name=value", "declare 0count=2",
            "export 'name with spaces=value'", "printf -v 9result '%s' value",
            "f() { local 5trace; }; f", "read 0value <<< value", "export bad:status")),
    ))


def shell_unknowns():
    yield from script_cases("shell", "bash", (
        ("train", "shell-wait-nonchild", UNKNOWN, tuple(f"wait {id}" for id in range(48001, 48009))),
        ("calibration", "shell-unsatisfied-builtin-state", UNKNOWN, (
            "return 7", "enable -n fixture_missing_builtin", "jobs %missing", "popd", "source ''",
            "fg %invalid", "bg %invalid", "disown %invalid")),
        ("validation", "shell-missing-export-function", UNKNOWN,
         tuple(f"export -f fixture_{name}" for name in NAMES)),
    ))


def storage_cases():
    folder, run = fixture_group("storage-kernel-full-device", "train", "storage")
    node = Path("/dev/full").stat()
    check = require(stat.S_ISCHR(node.st_mode) and (os.major(node.st_rdev), os.minor(node.st_rdev)) == (1, 7),
                    "The container exposes Linux /dev/full as character device major 1, minor 7.")
    source = write(folder / "allocation-request", "fixture\n")
    yield run("full-device", "storage.allocation_failed", "dd",
              [f"if={source.name}", "of=/dev/full", "bs=1", "count=1", "status=none"], [check],
              "The kernel device returns ENOSPC on write and persists no bytes.")
    folder, run = fixture_group("storage-absent-device-node", "calibration", "storage")
    for name in NAMES:
        path = Path(f"/dev/termsense-fixture-{name}")
        yield run(name, "storage.device_missing", "lsblk", [path],
                  [require(not path.exists(), f"{path} does not exist in the container.")],
                  "The requested block device node is absent from the isolated container.")
    folder, run = fixture_group("storage-invalid-ext4-structure", "validation", "storage")
    for index, name in enumerate(NAMES):
        path = folder / f"{name}.img"
        with path.open("wb") as image:
            image.truncate((3072 + index * 256) * 1024)
        setup("mke2fs", ["-q", "-F", "-t", "ext4", "-b", "1024", path.name], folder)
        setup("dumpe2fs", ["-h", path.name], folder)
        with path.open("r+b") as image:
            # ext4 primary superblock offset 1024, magic at byte 56.
            image.seek(1080)
            check = require(image.read(2) == bytes.fromhex("53ef"),
                            "Independently checked original ext4 superblock magic.")
            image.seek(1080)
            image.write(bytes(2))
            image.seek(1080)
            damaged = require(image.read(2) == bytes(2), "The primary superblock magic was cleared.")
        yield run(name, "storage.filesystem_corrupt", "fsck", ["-t", "ext4", "-n", str(path)],
                  [check, damaged],
                  "A valid isolated ext4 image was damaged before the read-only filesystem check.")


def storage_unknowns():
    for split, group, program in (
        ("train", "storage-dd-unsupported-assignment", "dd"),
        ("calibration", "storage-lsblk-unsupported-column", "lsblk"),
        ("validation", "storage-blkid-unsupported-output-format", "blkid"),
    ):
        folder, run = fixture_group(group, split, "storage")
        media = write(folder / "media.img", "fixture\n")
        for name in NAMES:
            if program == "dd":
                args = [f"fixture_{name}=1"]
                checked = "The provided operand is not a GNU dd keyword."
            elif program == "lsblk":
                args = ["--output", f"FIXTURE_{name.upper()}"]
                checked = "The requested Linux block inventory column is unsupported."
            else:
                args = ["--output", f"fixture_{name}", media.name]
                checked = require(media.is_file(), "The media argument is a regular fixture file.")
            yield run(name, UNKNOWN, program, args, [checked],
                      "A storage inspection request uses an unsupported operand or helper.")


def hardware_cases():
    folder, run = fixture_group("hardware-empty-module-index", "train", "hardware_security")
    for name in NAMES:
        yield run(name, "hardware.kernel_module_missing", "modprobe",
                  ["--show-depends", "-d", str(folder), f"fixture_{name}"],
                  [require(not (folder / "lib" / "modules").exists(), "The isolated module tree is empty.")],
                  "Show-depends performs metadata inspection only and the named module is absent.")
    for split, group, program in (
        ("calibration", "security-existing-file-nonexecutable", "bash"),
        ("validation", "security-parent-not-writable", "cp"),
    ):
        folder, run = fixture_group(group, split, "hardware_security")
        unprivileged = require(os.geteuid() != 0, "The fixture runs as a non-root user.")
        for name in NAMES:
            path = folder / name
            if program == "bash":
                write(path, "#!/bin/sh\nexit 0\n")
                path.chmod(0o600)
                check = require(path.is_file() and not os.access(path, os.X_OK),
                                "The existing file has no execute bit.")
                args = ["--noprofile", "--norc", "-c", f"./{name}"]
                why = "Kernel permission checking prevents execution of an existing file."
            else:
                path.mkdir(mode=0o500)
                source = write(folder / f"{name}.txt", "fixture\n")
                check = require(not os.access(path, os.W_OK), "Destination directory lacks write permission.")
                args = ["--", source.name, f"{name}/copy"]
                why = "Kernel permission checking prevents file creation in a read-only directory."
            yield run(name, "system.permission_denied", program, args, [unprivileged, check], why)


def hardware_unknowns():
    for split, group, program in (
        ("train", "hardware-invalid-modinfo-option", "modinfo"),
        ("calibration", "hardware-invalid-lscpu-output-column", "lscpu"),
        ("validation", "security-malformed-public-key", "openssl"),
    ):
        folder, run = fixture_group(group, split, "hardware_security")
        for name in NAMES:
            if program == "modinfo":
                args = [f"--fixture-{name}"]
                checked = "The requested introspection switch is absent from the command interface."
            elif program == "lscpu":
                args = [f"--extended=FIXTURE_{name.upper()}"]
                checked = "The requested CPU inventory column does not exist in lscpu."
            else:
                path = write(folder / f"{name}.pem", "fixture data without key encoding\n")
                args = ["pkey", "-pubin", "-in", path.name, "-noout"]
                checked = require(not path.read_bytes().startswith(b"-----BEGIN"),
                                  "The local input has no PEM public-key encoding.")
            yield run(name, UNKNOWN, program, args, [checked],
                      "The genuine inventory or key-file inspection failure has no supported catalog class.")


FIXTURES = (
    python_cases, python_unknowns, git_cases, git_unknowns, package_cases, package_unknowns,
    filesystem_cases, filesystem_unknowns, rust_cases, rust_unknowns, shell_cases, shell_unknowns,
    storage_cases, storage_unknowns, hardware_cases, hardware_unknowns,
)
