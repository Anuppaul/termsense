"""Installed PTY checks for scoped, nonexecuting manual repairs."""
import argparse
import gzip
from pathlib import Path
import shlex
import subprocess
import tempfile

from automatic_package_pty import shell_output


def exercise(shell):
    with tempfile.TemporaryDirectory(prefix="termsense-scope-", dir=Path.home()) as path:
        root = Path(path)
        present = root / "records.csv"
        absent = root / "recrods.csv"
        fixture = b"example row\n"
        present.write_bytes(fixture)
        original = shlex.join(["sed", "p", str(absent)])
        authorized = shlex.join(["termsense", "run", "--observe-root", path, "--"])
        status, output = shell_output(shell, f"{authorized} {original}")
        assert status == 2, (status, output)
        assert "Proposed manual repair:" in output and str(present) in output, output
        assert "Observed after failure:" in output and "Verify after repair:" in output, output
        assert "Searching the web" not in output and "example row" not in output, output
        assert present.read_bytes() == fixture and not absent.exists()

        status, output = shell_output(shell, f"termsense run -- {original}")
        assert status == 2 and "Proposed manual repair:" not in output, output

        # Separately controlled verification of the fixture's intended action.
        verified = subprocess.run(["sed", "p", str(present)], check=True, capture_output=True)
        assert verified.stdout == fixture * 2
        print(f"{shell}: scoped missing-input repair and native exit status PASS")

        wrong = root / "archive.pdf"
        right = root / "archive.gz"
        wrong.write_bytes(b"%PDF-1.4\nexample\n")
        right.write_bytes(gzip.compress(fixture))
        previous = wrong.read_bytes(), right.read_bytes()
        invalid = shlex.join(["gzip", "--test", str(wrong)])
        status, output = shell_output(shell, f"{authorized} {invalid}")
        assert status == 1 and "FormatMismatch" not in output, (status, output)
        assert "the native error identifies Gzip" in output, output
        assert "Proposed manual repair:" in output and str(right) in output, output
        assert "Searching the web" not in output and "Verify after repair:" in output, output
        assert previous == (wrong.read_bytes(), right.read_bytes())
        subprocess.run(["gzip", "--test", str(right)], check=True, capture_output=True)
        print(f"{shell}: verified existing format alternative and native exit status PASS")


if __name__ == "__main__":
    cli = argparse.ArgumentParser()
    cli.add_argument("shells", nargs="+", choices=("bash", "fish", "zsh"))
    for shell in cli.parse_args().shells:
        exercise(shell)
