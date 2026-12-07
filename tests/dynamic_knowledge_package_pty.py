"""Run frozen unfamiliar-command cases against an installed Debian package."""
import argparse
import hashlib
import io
import json
import lzma
import os
from pathlib import Path
import re
import shlex
import subprocess
import tarfile
import tempfile
import time

from automatic_package_pty import shell_output


FIXTURES = Path(__file__).with_name("fixtures") / "dynamic-knowledge-acceptance.json"
TIMING = re.compile(r"Dynamic timing \(ms\) (\w+)=([\d.]+)")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def exercise(shells, baseline):
    cases = json.loads(FIXTURES.read_text())["cases"]
    data = b"held-out terminal fixture\n"
    with tempfile.TemporaryDirectory(prefix="termsense-held-out-", dir=Path.home()) as directory:
        folder = Path(directory)
        (folder / "input.txt").write_bytes(data)
        (folder / "input.txt.xz").write_bytes(lzma.compress(data))
        (folder / "invalid.xz").write_bytes(b"not a compressed file\n")
        with tarfile.open(folder / "archive.tar", "w") as archive:
            item = tarfile.TarInfo("input.txt")
            item.size = len(data)
            archive.addfile(item, io.BytesIO(data))
        initial_digests = {item: digest(item) for item in folder.iterdir() if item.is_file()}
        for shell in shells:
            for number, case in enumerate(cases):
                command = [case["program"], *case["argv"]]
                shell_line = f"cd {shlex.quote(directory)}\ntermsense run -- {shlex.join(command)}"
                cache = folder / f"cache-{shell}-{number}"
                started = time.monotonic()
                status, output = shell_output(
                    shell, shell_line, XDG_CACHE_HOME=str(cache), TERMSENSE_RESEARCH_TIMINGS="1"
                )
                duration = (time.monotonic() - started) * 1000
                outcome = {
                    "shell": shell,
                    "command": command,
                    "status": status,
                    "elapsed_ms": duration,
                    "timings": {key: float(value) for key, value in TIMING.findall(output)},
                    "output": output,
                }
                if not baseline:
                    native = subprocess.run(command, cwd=folder, capture_output=True, text=True,
                                            env=dict(os.environ, LC_ALL="C"))
                    assert status == native.returncode != 0, outcome
                    diagnostic = subprocess.run(
                        ["termsense", "dynamic-diagnose", "--status", str(status), "--", *command],
                        cwd=folder, env=dict(os.environ, XDG_CACHE_HOME=str(cache)),
                        input=native.stderr, capture_output=True, text=True, check=True,
                    )
                    structured = json.loads(diagnostic.stdout)
                    assert structured["knowledge"]["package"], structured
                    assert structured["knowledge"]["version"], structured
                    assert not structured["network_used"] and not structured["repair_executed"], structured
                    category = structured["context"]["category"]
                    if category == "invalid_option" and structured["decision"].get("abstain") == "unsupported_option":
                        category = "unsupported_option"
                    outcome["category"] = category
                    outcome["diagnosis_correct"] = category == case["category"]
                    assert outcome["diagnosis_correct"], outcome
                    expected = case["expected_option"]
                    if expected:
                        assert "Suggested solution (manual):" in output, outcome
                        assert "recommend" in structured["decision"], structured
                        repair = structured["decision"]["recommend"]
                        corrected = [expected, *case["argv"][1:]]
                        assert repair["argv"] == corrected, structured
                        assert repair["sources"] and all(
                            source["kind"] == "local_documentation" and source["compatibility"] == "installed"
                            for source in repair["sources"]
                        ), repair
                        postcheck = subprocess.run(
                            [case["program"], *corrected], cwd=folder, capture_output=True, check=True
                        )
                        assert postcheck.stdout == {"sed": data, "tar": b"input.txt\n", "xz": b""}[case["program"]], postcheck
                        warm_status, warm_output = shell_output(
                            shell, shell_line, XDG_CACHE_HOME=str(cache), TERMSENSE_RESEARCH_TIMINGS="1"
                        )
                        assert status == warm_status and "knowledge_cached=" in warm_output, warm_output
                        outcome["warm"] = {key: float(value) for key, value in TIMING.findall(warm_output)}
                        outcome["accepted"] = True
                    else:
                        assert "Suggested solution (manual):" not in output, outcome
                        assert "abstain" in structured["decision"], structured
                        outcome["accepted"] = False
                print(json.dumps(outcome), flush=True)
        assert all(digest(path) == sha for path, sha in initial_digests.items())


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("shells", nargs="+", choices=("bash", "fish", "zsh"))
    parser.add_argument("--baseline", action="store_true")
    args = parser.parse_args()
    exercise(args.shells, args.baseline)
