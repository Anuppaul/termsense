"""Exercise the installed adapters in fresh, real PTY login sessions."""
import argparse
import errno
import os
import pty
import re
import select
import signal
import termios
import time


def shell_output(shell, command, **environment):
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
        env.update(environment)
        os.execvpe(shell, [shell, "-i"], env)
    if shell == "fish":
        prompt = "function fish_prompt; end; function fish_right_prompt; end"
        exit_command = "exit $status"
    else:
        prompt = "PS1=; PS2="
        exit_command = "exit $?"
    marker = "__TERMSENSE_PTY_READY__\n"
    os.write(terminal, f"{prompt}\nprintf '{marker.rstrip()}\\n'\n{command}\n{exit_command}\n".encode())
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
        else:
            raise TimeoutError(f"{shell} did not complete {command!r}")
        result, status = os.waitpid(pid, os.WNOHANG)
        if result == 0:
            # The PTY master may report EIO just before the child exits.
            if time.monotonic() >= end:
                raise TimeoutError(f"{shell} did not complete {command!r}")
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
        native = "\n".join(line for line in output.splitlines()
                           if not line.startswith(("TermSense:", "  Check the spelling")))
        assert native.strip() == baseline[1].strip(), (native, baseline)
    print(f"{shell}: real PTY {'post-purge' if purge else 'automatic integration'} PASS")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("shells", nargs="+", choices=("bash", "zsh", "fish"))
    parser.add_argument("--purged", action="store_true")
    parser.add_argument("--ubuntu", action="store_true")
    arguments = parser.parse_args()
    for shell in arguments.shells:
        exercise(shell, arguments.purged, arguments.ubuntu)
