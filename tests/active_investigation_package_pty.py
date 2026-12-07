"""Prove the packaged advice against real failed operations in each shell."""
import argparse
import os
from pathlib import Path
import shlex
import stat
import subprocess
import tempfile

from automatic_package_pty import shell_output


def diagnose(shell, root, source, output):
    invocation = ["cp", str(source), str(output)]
    scoped = ["termsense", "run", "--observe-root", str(root), "--", *invocation]
    status, result = shell_output(shell, shlex.join(scoped), offline=False)
    assert status == 1, result
    for line in ("Root cause:", "Recommended solution (manual):", "Why this solution:",
                 "Verification:"):
        assert line in result, result
    assert "Searching the web" not in result, result
    status, unscoped = shell_output(shell, shlex.join(["termsense", "run", "--", *invocation]))
    assert status == 1 and "Recommended solution (manual):" not in unscoped, unscoped
    return result


def exercise(shell):
    assert os.geteuid() != 0
    with tempfile.TemporaryDirectory(prefix="termsense-active-", dir=Path.home()) as directory:
        root = Path(directory)
        source = root / "input"
        contents = b"native copy fixture\n"
        source.write_bytes(contents)

        missing_parent = root / "missing"
        output = missing_parent / "result"
        result = diagnose(shell, root, source, output)
        assert str(missing_parent) in result and not missing_parent.exists(), result
        missing_parent.mkdir()
        subprocess.run(["cp", str(source), str(output)], check=True, capture_output=True)
        assert output.read_bytes() == contents

        source.chmod(0)
        output = root / "owner-read-result"
        result = diagnose(shell, root, source, output)
        assert "owner read" in result.lower(), result
        assert stat.S_IMODE(source.stat().st_mode) == 0 and not output.exists()
        source.chmod(stat.S_IRUSR)
        subprocess.run(["cp", str(source), str(output)], check=True, capture_output=True)
        assert output.read_bytes() == contents
        print(f"{shell}: two scoped manual repairs independently verified; unscoped advice withheld")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("shells", nargs="+", choices=("bash", "fish", "zsh"))
    for supported_shell in parser.parse_args().shells:
        exercise(supported_shell)
