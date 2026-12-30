"""Exercise the installed adapters in fresh, real PTY login sessions."""
import argparse
import errno
import json
import os
import pty
import re
import select
import shutil
import signal
import subprocess
import termios
import tempfile
import time


def shell_output(shell, command, *, answer=None, offline=True, **environment):
    pid, terminal = pty.fork()
    if pid == 0:
        attributes = termios.tcgetattr(0)
        attributes[3] &= ~termios.ECHO
        termios.tcsetattr(0, termios.TCSANOW, attributes)
        os.chdir(os.environ["HOME"])
        env = {key: value for key, value in os.environ.items()
               if not key.startswith(("TERMSENSE_", "GIT_"))}
        env.update(LC_ALL="C", TERM="dumb", NO_COLOR="1", HISTFILE="/dev/null",
                   PYTHONHASHSEED="0")
        if offline:
            env["TERMSENSE_RESEARCH_OFFLINE"] = "1"
        env.update(environment)
        os.execvpe(shell, [shell, "-i"], env)
    if shell == "fish":
        prompt = "function fish_prompt; end; function fish_right_prompt; end"
        exit_command = "exit $status"
    else:
        prompt = "PS1=; PS2="
        exit_command = "exit $?"
    marker = "__TERMSENSE_PTY_READY__\n"
    input_lines = f"{prompt}\nprintf '{marker.rstrip()}\\n'\n{command}\n"
    if answer is None:
        input_lines += f"{exit_command}\n"
    os.write(terminal, input_lines.encode())
    chunks = []
    end = time.monotonic() + 15
    try:
        while time.monotonic() < end:
            if not select.select([terminal], [], [], max(0, end - time.monotonic()))[0]:
                break
            try:
                data = os.read(terminal, 65536)
            except OSError as exc:
                if exc.errno != errno.EIO:
                    raise
                break
            if not data:
                break
            chunks.append(data)
            if answer is not None and b"Type yes within 10 seconds" in b"".join(chunks):
                os.write(terminal, f"{answer}\n{exit_command}\n".encode())
                answer = None
        else:
            raise TimeoutError((shell, command, b"".join(chunks)[-2000:]))
        result, status = os.waitpid(pid, os.WNOHANG)
        if result == 0:
            # The PTY master may report EIO just before the child exits.
            if time.monotonic() >= end:
                raise TimeoutError((shell, command, b"".join(chunks)[-2000:]))
            _, status = os.waitpid(pid, 0)
    except BaseException:
        try:
            os.kill(pid, signal.SIGKILL)
            os.waitpid(pid, 0)
        except ProcessLookupError:
            pass
        raise
    finally:
        os.close(terminal)
    output = b"".join(chunks).decode(errors="replace").replace("\r", "")
    output = re.sub(r"\x1b\[[0-?]*[ -/]*[@-~]", "", output)
    assert marker in output, (shell, command, output)
    return os.waitstatus_to_exitcode(status), output.split(marker, 1)[1]


def checked(shell, command, status, symptom=None, diagnoses=0, **environment):
    result, output = shell_output(shell, command, **environment)
    notices = re.findall(r"(?m)^TermSense(?:[: ]|$).*", output)
    assert result == status, (shell, command, result, output)
    assert len(notices) == diagnoses, (shell, command, notices, output)
    if symptom is not None:
        assert symptom.lower() in output.lower(), (shell, command, output)
    return output


def exercise(shell, purge, ubuntu):
    cases = [
        ("git status", 128, "not a git repository"),
        ("git -C /tmp status", 128, "not a git repository"),
        ('python3 -c "import nonexistent_module_123"', 1, "ModuleNotFoundError"),
        ("ls /nonexistent_directory_123", 2, "No such file or directory"),
        ("cat /nonexistent_file_123", 1, "No such file or directory"),
        ("cd /nonexistent_directory_123", 1,
         "does not exist" if shell == "fish" else "No such file or directory"),
        ("stat /nonexistent_file_123", 1, "No such file or directory"),
        ("head /nonexistent_file_123", 1, "No such file or directory"),
        ("tail /nonexistent_file_123", 1, "No such file or directory"),
    ]
    for command, status, symptom in cases:
        checked(shell, command, status, symptom, diagnoses=0 if purge else 1)
    checked(shell, "ls /tmp", 0)
    checked(shell, 'python3 -c "print(123)"', 0, "123")
    checked(shell, "git -C /tmp status > /dev/null", 128, "not a git repository")
    checked(shell, "git -C /tmp status", 128, "not a git repository", TERMSENSE_BYPASS="1")
    checked(shell, "TERMSENSE_BYPASS=1 git -C /tmp status", 128, "not a git repository")
    checked(shell, "git -C /tmp status | cat /dev/stdin", 0, "not a git repository")
    if not purge:
        if ubuntu and shell == "bash":
            output = checked(
                shell, "alias ls='ls --color=auto'\nls -- '/tmp/termsense absent entry'",
                2, "No such file or directory", diagnoses=1,
            )
            assert "ls -ld -- '/tmp/termsense absent entry'" in output, output
            assert "ls -la -- '/tmp'" in output and "Next: pwd" not in output, output
        checked(shell, "termsense_disable; git -C /tmp status", 128, "not a git repository")
        checked(shell, "git -C /tmp status\ngit -C /tmp status", 128,
                "not a git repository", diagnoses=2)
        context = checked(
            shell,
            "TERMSENSE_EXPERIMENTAL=1 TERMSENSE_INTERPRET=1 TERMSENSE_CONTEXT_ROOT=/dev "
            "termsense run -- lsblk /dev/termsense-context-fixture-absent",
            32,
            "Current local observation: the operand is absent.",
            diagnoses=1,
        )
        assert "Manual verification:" in context, context
    if ubuntu and shell == "bash":
        baseline = shell_output(shell, "ccd", TERMSENSE_BYPASS="1")
        assert baseline[0] == 127 and "ccd" in baseline[1], baseline
        output = checked(shell, "ccd", 127, "ccd", diagnoses=0 if purge else 1)
        native = output.partition("TermSense:")[0]
        # Ubuntu may order equally ranked suggestions differently per process.
        def native_lines(text):
            return sorted(line for line in text.strip().splitlines() if line != "exit")
        assert native_lines(native) == native_lines(baseline[1]), (native, baseline)
    print(f"{shell}: real PTY {'post-purge' if purge else 'automatic integration'} PASS")


def exercise_typo(shell):
    status, output = shell_output(shell, "NVIDIA SMI")
    assert status == 127 and output.count("TermSense:") == 1, output
    assert "nvidia-smi" in output and "hyphen" in output, output
    assert "Searching the web" not in output, output
    status, output = shell_output(shell, "gti status", offline=False)
    assert status == 127 and output.count("TermSense:") == 1, output
    assert "Adjacent character transposition detected." in output, output
    assert "    git status" in output and "Searching the web" not in output, output
    status, output = shell_output(shell, "gti unsupported-subcommand", offline=False)
    assert status == 127 and "TermSense: Command not found." in output, output
    assert "Suggested solution:" not in output, output
    assert "Searching the web" in output, output
    print(f"{shell}: contextual typo correction and unsupported argument PASS")


def exercise_contextual_syntax(shell):
    corrections = (
        ("git stats", "git status", "git: 'stats' is not a git command"),
        ("git -C /tmp stats", "git -C /tmp status", "git: 'stats' is not a git command"),
        ("git brach", "git branch", "git: 'brach' is not a git command"),
        ("git --hlep", "git --help", "unknown option: --hlep"),
        ("python3 --versoin", "python3 --version", r"[Uu]nknown option:? --versoin"),
    )
    for original, corrected, symptom in corrections:
        native_status, native_output = shell_output(shell, original, TERMSENSE_BYPASS="1")
        status, output = shell_output(shell, original, offline=False, TERMSENSE_RESEARCH_TIMINGS="1")
        assert status == native_status != 0, (shell, original, status, native_status, output)
        assert output.count("TermSense:") == 1, (shell, original, output)
        native_before_notice = output.partition("TermSense:")[0]
        native_start = re.search(symptom, native_output)
        captured_start = re.search(symptom, native_before_notice)
        assert native_start and captured_start, (shell, original, native_output, output)
        # Ignore the input redraw and the harness's final exit command.
        native_lines = native_output[native_start.start():].splitlines()
        if native_lines[-1].endswith(("exit", "exit $?", "exit $status")):
            native_lines.pop()
        assert native_before_notice[captured_start.start():].splitlines() == native_lines, (
            shell, original, native_output, output,
        )
        suggestion = output.partition("Suggested solution:\n")[2]
        assert corrected in (line.strip() for line in suggestion.splitlines()), (shell, original, output)
        assert "Searching the web" not in output and "Research timing" not in output, (shell, original, output)

    for original in ("git --termsense-unrecognized", "python3 --termsense-unknown-option", "ls --al"):
        native_status, _ = shell_output(shell, original, TERMSENSE_BYPASS="1")
        status, output = shell_output(shell, original, offline=False, TERMSENSE_RESEARCH_TIMINGS="1")
        assert status == native_status != 0, (shell, original, status, native_status, output)
        assert output.count("TermSense:") == 1, (shell, original, output)
        assert "Suggested solution:" not in output, (shell, original, output)
        assert "Searching the web" in output and "Web research: no verified solution found" in output, (
            shell, original, output,
        )

    checked(shell, "git -c alias.stats=version stats", 0, "git version")
    with tempfile.TemporaryDirectory(dir=os.environ["HOME"]) as config:
        os.mkdir(os.path.join(config, "git"), 0o700)
        with open(os.path.join(config, "git", "config"), "w", encoding="utf-8") as stream:
            stream.write("[alias]\n    stats = !test -t 2 && echo native-git-alias\n")
        checked(shell, "git stats", 0, "native-git-alias\n", XDG_CONFIG_HOME=config)
    checked(shell, "alias git='echo native-alias'\ngit stats", 0, "native-alias stats\n")
    checked(shell, "python3 --versoin | cat /dev/stdin", 0, "unknown option")
    checked(shell, "python3 --versoin >/dev/null", 2, "unknown option")
    print(f"{shell}: contextual subcommands, flags, unresolved syntax and native bypass PASS")

    git_context = checked(shell, "git -C /tmp status", 128, "not a git repository", diagnoses=1)
    assert "git -C '/tmp' rev-parse --show-toplevel" in git_context, git_context
    python_context = checked(
        shell, 'python3 -c "import nonexistent_module_123"', 1, "ModuleNotFoundError", diagnoses=1,
    )
    assert "Missing import: nonexistent_module_123." in python_context, python_context
    assert "python3 -c 'import sys; print(sys.executable)'" in python_context, python_context
    assert "pip install nonexistent_module_123" not in python_context, python_context
    print(f"{shell}: Git directory and Python interpreter guidance PASS")


def exercise_doctor():
    installed = "/usr/bin/termsense"
    with tempfile.TemporaryDirectory() as root:
        alternate = os.path.join(root, "termsense")
        env = dict(os.environ, PATH=f"{root}:/bin:/usr/bin")

        def report(executable):
            return subprocess.run(
                [executable, "doctor"], env=env, text=True, capture_output=True, check=True,
            ).stdout

        os.symlink(installed, alternate)
        output = report("termsense")
        assert f'Active binary: "{installed}"' in output, output
        assert f'Debian-installed binary: "{installed}"' in output, output
        assert f'PATH first match: "{alternate}"' in output, output
        assert "Duplicate installations" not in output and "PATH shadowing" not in output, output

        os.unlink(alternate)
        shutil.copy2(installed, alternate)
        output = report("termsense")
        assert f'Active binary: "{alternate}"' in output, output
        assert f'Debian-installed binary: "{installed}"' in output, output
        assert "Duplicate installations" in output and "PATH shadowing" in output, output
        explicit = report(installed)
        assert f'Active binary: "{installed}"' in explicit, explicit
        assert f'PATH first match: "{alternate}"' in explicit, explicit
        assert os.path.isfile(alternate) and os.path.isfile(installed)
    print("Installed doctor: Debian binary, PATH shadowing and symlink deduplication PASS")


def exercise_research_policy():
    """Exercise real installed command capture in an offline disposable image."""
    with tempfile.TemporaryDirectory() as root:
        config, cache = os.path.join(root, "config"), os.path.join(root, "cache")
        os.mkdir(config, 0o700)
        os.mkdir(cache, 0o700)
        paths = dict(XDG_CONFIG_HOME=config, XDG_CACHE_HOME=cache)
        command = "git -C /tmp status"

        def policy(*args):
            return subprocess.run(
                ["termsense", "research-policy", *args],
                env=dict(os.environ, **paths), text=True, capture_output=True, check=True,
            ).stdout

        def captured(**options):
            status, output = shell_output("bash", command, offline=False, **paths, **options)
            assert status == 128 and output.count("TermSense:") == 1, output
            return output

        assert "Automatic public-source research is on" in policy("status")
        offline = captured(TERMSENSE_RESEARCH_OFFLINE="1")
        assert "Research consent:" not in offline and "Searching the web" not in offline, offline
        first = captured(TERMSENSE_RESEARCH_TIMINGS="1")
        assert first.index("Git could not find") < first.index("Searching the web")
        assert "Research consent:" not in first and "findings=unavailable" in first, first
        status, fish = shell_output("fish", command, offline=False, **paths)
        assert status == 128 and "Searching the web" in fish and "Research consent:" not in fish, fish
        policy("ask", "github")
        status, output = shell_output("bash", "NVIDIA SMI --token=PRIVATE", offline=False,
                                      answer="no", **paths)
        consent = " ".join(output.partition("Research consent:")[2].split())
        assert status == 127 and "nvidia-smi command not found Linux" in consent, output
        assert "PRIVATE" not in consent and "Searching the web" not in output, output
        status, output = shell_output("bash", "termsense fix --search -- example tool",
                                      offline=False, answer="no", **paths)
        assert status == 0 and "example-tool command not found" in output, output
        assert "Searching the web" not in output, output
        declined = captured(answer="no")
        assert declined.index("Git could not find") < declined.index("Research consent:")
        assert "git not a git repository" in declined and "GitHub Issues" in declined
        assert "Research timing" not in declined and "Source:" not in declined
        interrupted = captured(answer="\x03", TERMSENSE_RESEARCH_TIMINGS="1")
        assert "Research consent:" in interrupted and "Research timing" not in interrupted
        assert "Research consent:" not in captured(TERMSENSE_RESEARCH_OFFLINE="1")

        token = policy("session", "github").strip()
        policy("revoke")
        revoked = captured(TERMSENSE_RESEARCH_SESSION=token, TERMSENSE_RESEARCH_TIMINGS="1")
        assert "Research timing" not in revoked and "Research consent:" not in revoked
        policy("persistent", "github")
        assert "findings=unavailable" in captured(TERMSENSE_RESEARCH_TIMINGS="1")
        policy("auto")
        automatic = captured(TERMSENSE_RESEARCH_TIMINGS="1")
        assert "Searching the web" in automatic and "findings=unavailable" in automatic
        assert "Research consent:" not in automatic
        policy("revoke")
        assert "Searching the web" not in captured()
        status, success = shell_output("bash", "ls /etc/os-release", **paths,
                                       TERMSENSE_RESEARCH_TIMINGS="1")
        assert status == 0 and "TermSense:" not in success and "Research timing" not in success
    # An older policy stays inactive without opening a prompt.
    with tempfile.TemporaryDirectory() as root:
        paths = dict(XDG_CONFIG_HOME=os.path.join(root, "config"),
                     XDG_CACHE_HOME=os.path.join(root, "cache"))
        subprocess.run(
            ["termsense", "research-policy", "persistent", "github"],
            env=dict(os.environ, **paths), capture_output=True, check=True,
        )
        settings = os.path.join(paths["XDG_CONFIG_HOME"], "termsense", "research-policy.json")
        with open(settings, encoding="utf-8") as stream:
            old = json.load(stream)
        old["scope"] -= 1
        with open(settings, "w", encoding="utf-8") as stream:
            json.dump(old, stream)
        status, output = shell_output("bash", "git -C /tmp status", offline=False, **paths)
        assert status == 128 and "TermSense:" in output, output
        assert "Research consent:" not in output and "Searching the web" not in output, output
    print("Installed research policy: prompt-free default, explicit ask, interrupt, offline override, revocation, unavailable provider, success PASS")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("shells", nargs="+", choices=("bash", "zsh", "fish"))
    parser.add_argument("--purged", action="store_true")
    parser.add_argument("--ubuntu", action="store_true")
    arguments = parser.parse_args()
    for shell in arguments.shells:
        exercise(shell, arguments.purged, arguments.ubuntu)
        if not arguments.purged:
            exercise_typo(shell)
            exercise_contextual_syntax(shell)
    if "bash" in arguments.shells and not arguments.purged:
        exercise_doctor()
        exercise_research_policy()
