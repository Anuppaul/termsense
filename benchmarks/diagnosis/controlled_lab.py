#!/usr/bin/env python3
"""Collect Class B evidence from the fixed fixture suite in disposable containers."""

import argparse
import concurrent.futures
import hashlib
import importlib
import json
import os
import platform
import re
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
MODULES = ("controlled_fixtures", "controlled_service_fixtures")
INTELLIGENCE_MODULE = "controlled_intelligence_fixtures"
SUPPORT_MODULE = "controlled_intelligence_support"
CONTEXT_MODULE = "controlled_context_fixtures"
ACCURACY_MODULE = "controlled_accuracy_fixtures"
SUITES = {"original": MODULES, "intelligence": (INTELLIGENCE_MODULE,), "intelligence-support": (SUPPORT_MODULE,), "context": (CONTEXT_MODULE,), "accuracy": (ACCURACY_MODULE,)}
MAX_BATCH_OUTPUT = 4 * 1024 * 1024


def docker_command(image, modules=MODULES):
    command = [
        "docker", "run", "--rm", "--network=none", "--read-only",
        "--user=65534:65534", "--cap-drop=ALL", "--security-opt=no-new-privileges",
        "--pids-limit=128", "--memory=512m", "--cpus=1", "--hostname=termsense-lab",
        "--tmpfs=/tmp:rw,nosuid,nodev,mode=1777,size=96m",
        "--tmpfs=/run:rw,nosuid,nodev,mode=1777,size=16m",
        "--env=HOME=/tmp", "--env=CARGO_HOME=/tmp/cargo", "--env=CARGO_NET_OFFLINE=true",
        "--env=PYTHONDONTWRITEBYTECODE=1", "--env=LC_ALL=C", "--workdir=/tmp",
    ]
    for name in ("controlled_lab", *modules):
        command += ["--mount", f"type=bind,src={HERE / (name + '.py')},dst=/lab/{name}.py,readonly"]
    return [*command, "--entrypoint=/usr/bin/python3", image, "/lab/controlled_lab.py"]


def assemble(observations, distribution, image_id, kernel=None):
    from independent_dataset import SPLITS, normalize, review_domain, scopes, validate_text
    from review_dataset import fingerprint

    catalog = scopes()
    ids = set()
    families = {}
    seen = {}
    rows = []
    duplicates = []
    for case in observations:
        case_id, group, part = (case[key] for key in ("case_id", "group", "split"))
        program = case.get("program", Path(case["executable"]).name)
        text, label, status, domain = (case[key] for key in ("stderr", "expected", "exit_status", "domain"))
        validate_text(program, text)
        if (not re.fullmatch(r"[A-Za-z0-9._-]{1,180}", case_id)
                or not re.fullmatch(r"[A-Za-z0-9._-]{1,180}", group)
                or type(status) is not int or not 1 <= status <= 128
                or part not in SPLITS or not domain or review_domain(label, domain) != domain
                or (label != "__unknown__" and program not in catalog.get(label, set()))
                or not Path(case["executable"]).is_absolute()
                or not isinstance(case["arguments"], list)
                or not all(isinstance(arg, str) for arg in case["arguments"])
                or not isinstance(case["preconditions"], list)
                or not case["preconditions"]
                or not all(isinstance(item, str) and item.strip() for item in case["preconditions"])
                or not case["executable_version"].strip() or not case["justification"].strip()):
            raise ValueError(f"Ineligible controlled observation: {case_id}")
        if case_id in ids or families.setdefault(group, part) != part:
            raise ValueError(f"Duplicate ID or fixture family leakage: {case_id}")
        ids.add(case_id)

        evidence = {k: case[k] for k in ("executable", "arguments", "executable_version",
                                          "preconditions", "justification")}
        evidence["environment"] = dict(image_id=image_id, network="none", isolation="docker",
                                       kernel=kernel, uid=65534)
        if "cwd" in case:
            evidence["environment"]["cwd"] = case["cwd"]
        evidence["distribution"] = distribution
        if "context_root" in case:
            root = case["context_root"]
            cwd = case.get("cwd")
            if (not isinstance(root, str) or not isinstance(cwd, str)
                    or not Path(root).is_absolute() or root != cwd
                    or Path(root).parent != Path("/tmp/termsense-fixtures")):
                raise ValueError(f"Ineligible controlled context root: {case_id}")
            evidence["context_root"] = root
        row = dict(id=case_id, program=program, text=text, expected=label, split=part,
                   group=group, domain=domain, exit_status=status, provenance="controlled_execution",
                   review_state="fixture_verified", confirmed_cause=True, execution_evidence=evidence)
        evidence["sha256"] = fingerprint(row)
        key = normalize(text)
        owner = (part, domain, label, case_id)
        previous = seen.setdefault(key, owner)
        if previous != owner:
            if previous[:3] != owner[:3]:
                raise ValueError(f"Diagnostic leakage or conflicting evidence: {previous[3]} / {case_id}")
            duplicates.append(dict(retained=previous[3], duplicate=case_id, evidence=row))
            continue

        rows.append(row)
    if not rows:
        raise ValueError("No controlled execution evidence")
    return rows, duplicates


def fixture_functions(module):
    if module not in (*MODULES, INTELLIGENCE_MODULE, SUPPORT_MODULE, CONTEXT_MODULE, ACCURACY_MODULE):
        raise ValueError("Unknown fixture module")
    return importlib.import_module(module).FIXTURES


def worker(module, job):
    status = Path("/proc/self/status").read_text()
    if (os.getuid() != 65534 or not Path("/.dockerenv").is_file()
            or set(os.listdir("/sys/class/net")) != {"lo"}
            or not re.search(r"^CapEff:\s+0+$", status, re.M)
            or not re.search(r"^NoNewPrivs:\s+1$", status, re.M)
            or not os.statvfs("/").f_flag & os.ST_RDONLY):
        raise ValueError("Fixtures require an isolated, offline, unprivileged container")
    distribution = platform.freedesktop_os_release()
    rows = list(fixture_functions(module)[job]())
    print(json.dumps(dict(distribution=dict(id=distribution["ID"],
                                          version_id=distribution["VERSION_ID"],
                                          pretty_name=distribution["PRETTY_NAME"]),
                          kernel=platform.release(), rows=rows), ensure_ascii=True))


def collect(image, workers, output, report, suite="original"):
    from review_dataset import write_new

    if output.resolve() == report.resolve() or output.exists() or report.exists():
        raise ValueError("Supply distinct new evidence and report paths")
    image_id = subprocess.check_output(["docker", "image", "inspect", "--format={{.Id}}", "--", image],
                                       text=True, timeout=15).strip()
    if not re.fullmatch(r"sha256:[a-f0-9]{64}", image_id):
        raise ValueError("Build the offline lab image first")
    modules = {
        "original": MODULES,
        "intelligence": (*MODULES, INTELLIGENCE_MODULE),
        "intelligence-support": (*MODULES, INTELLIGENCE_MODULE, SUPPORT_MODULE),
        "context": (*MODULES, CONTEXT_MODULE),
        "accuracy": (*MODULES, CONTEXT_MODULE, ACCURACY_MODULE),
    }[suite]
    sources = [HERE / (name + ".py") for name in ("controlled_lab", *modules)]
    source_digests = {source.name: hashlib.sha256(source.read_bytes()).hexdigest() for source in sources}
    jobs = [(module, job) for module in SUITES[suite] for job in range(len(fixture_functions(module)))]

    def run(job):
        module, index = job
        command = [*docker_command(image_id, modules), "--worker", module, str(index)]
        process = subprocess.run(command, capture_output=True, timeout=180)
        if process.returncode or len(process.stdout) > MAX_BATCH_OUTPUT:
            detail = process.stderr[-4096:].decode("utf-8", errors="replace")
            raise ValueError(f"Fixture batch failed: {module} #{index}: {detail}")
        return json.loads(process.stdout)

    with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as pool:
        batches = list(pool.map(run, jobs))
    if source_digests != {source.name: hashlib.sha256(source.read_bytes()).hexdigest() for source in sources}:
        raise ValueError("Fixture source changed during collection")
    distribution = batches[0]["distribution"]
    kernel = batches[0]["kernel"]
    if any(batch["distribution"] != distribution or batch["kernel"] != kernel for batch in batches):
        raise ValueError("Fixture workers used inconsistent execution environments")
    observations = [row for batch in batches for row in batch["rows"]]
    rows, duplicates = assemble(observations, distribution, image_id, kernel)
    write_new(output, rows)
    result = dict(evidence_class="controlled-execution", suite=suite, executed=len(observations),
                  retained=len(rows), duplicates=duplicates, image=image_id, fixture_sources=source_digests,
                  independent_field_validation=False)
    write_new(report, result)
    print(json.dumps({**result, "duplicates": len(duplicates)}, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", default="termsense-controlled-lab:bookworm")
    parser.add_argument("--workers", type=int, choices=range(1, 9), default=4)
    parser.add_argument("--output", type=Path)
    parser.add_argument("--report", type=Path)
    parser.add_argument("--suite", choices=SUITES, default="original")
    parser.add_argument("--worker", nargs=2, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.worker:
        worker(args.worker[0], int(args.worker[1]))
    else:
        if args.output is None or args.report is None:
            parser.error("--output and --report are required")
        collect(args.image, args.workers, args.output, args.report, args.suite)


if __name__ == "__main__":
    main()
