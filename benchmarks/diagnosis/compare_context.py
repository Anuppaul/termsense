#!/usr/bin/env python3
"""Compare stderr-only and live contextual interpretations of a frozen fixture suite."""

import argparse
import contextlib
import hashlib
import importlib
import io
import json
import math
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from controlled_lab import (
    CONTEXT_MODULE, HERE, MAX_BATCH_OUTPUT, MODULES, SUITES, assemble, docker_command,
    fixture_functions, worker,
)

LIVE_SUITES = ("context", "accuracy")
EXECUTION_FIELDS = ("executable", "executable_version", "arguments", "preconditions", "justification")
CASE_FIELDS = ("group", "domain", "split", "program", "expected", "exit_status")


def evidence_digest(fields):
    return hashlib.sha256(json.dumps(fields, ensure_ascii=True, sort_keys=True,
                                     separators=(",", ":")).encode("ascii")).hexdigest()


def raw_projection(raw):
    fields = {key: raw[key] for key in (*CASE_FIELDS, *EXECUTION_FIELDS)}
    fields.update(id=raw["case_id"], text=raw["stderr"], cwd=raw.get("cwd"),
                  context_root=raw.get("context_root"), incomplete=raw.get("incomplete", False))
    return evidence_digest(fields)


def frozen_projection(row):
    evidence = row["execution_evidence"]
    fields = {key: row[key] for key in CASE_FIELDS}
    fields.update({key: evidence[key] for key in EXECUTION_FIELDS})
    fields.update(id=row["id"], text=row["text"], cwd=evidence["environment"].get("cwd"),
                  context_root=evidence.get("context_root"), incomplete=row.get("incomplete", False))
    return evidence_digest(fields)


def verify_replay(raw, frozen):
    case_id = raw["case_id"]
    if case_id not in frozen or raw_projection(raw) != frozen[case_id]:
        raise ValueError(f"Live fixture differs from frozen evidence: {case_id}")


def context_command(binary, raw, *, contextual):
    command = [str(binary), "interpret", raw["program"], "--status", str(raw["exit_status"])]
    if raw.get("incomplete", False):
        command.append("--incomplete")
    command.extend("--arg=" + argument for argument in raw["arguments"])
    if contextual and raw.get("context_root") is not None:
        if not Path(raw["context_root"]).is_absolute():
            raise ValueError("Context scope must be explicit and absolute")
        command.extend(["--context-root", raw["context_root"]])
    return command


def score_live_case(raw, modes):
    results = {}
    # Alternate order by case ID to limit startup/order bias.
    order = tuple(modes)
    shift = hashlib.sha256(raw["case_id"].encode("ascii")).digest()[0] % len(order)
    for mode in order[shift:] + order[:shift]:
        command = context_command(modes[mode], raw, contextual=(mode == "context"))
        start = time.perf_counter_ns()
        result = subprocess.run(command, input=raw["stderr"], text=True, capture_output=True,
                                cwd=raw.get("cwd"), timeout=10, check=False)
        elapsed = (time.perf_counter_ns() - start) / 1e6
        if result.returncode:
            raise ValueError(f"Native {mode} failed for {raw['case_id']}: {result.stderr[:256]}")
        results[mode] = {"report": json.loads(result.stdout), "elapsed_ms": elapsed}
    return results


def collection_modules(collection):
    suite = collection.get("suite")
    if suite not in LIVE_SUITES or suite not in SUITES:
        raise ValueError("Collection report does not describe an approved live suite")
    selected = SUITES[suite]
    mounted = tuple(dict.fromkeys((*MODULES, CONTEXT_MODULE, *selected)))
    expected_sources = {"controlled_lab.py", *(name + ".py" for name in mounted)}
    if set(collection["fixture_sources"]) != expected_sources:
        raise ValueError("Collection report does not bind the live suite dependency files")
    return selected, mounted


def evaluate_worker(module, job):
    if not any(module in SUITES.get(suite, ()) for suite in LIVE_SUITES):
        raise ValueError("Unknown contextual fixture module")
    frozen = json.load(sys.stdin)
    modes = {"stderr_only": Path("/tools/candidate"), "context": Path("/tools/candidate")}
    if Path("/tools/baseline").is_file():
        modes["baseline"] = Path("/tools/baseline")

    results = {}

    def observe_case(raw):
        verify_replay(raw, frozen)
        case_id = raw["case_id"]
        if case_id in results:
            raise ValueError(f"Duplicate live case callback: {case_id}")
        results[case_id] = score_live_case(raw, modes)

    fixtures = importlib.import_module(module)
    fixtures.observe_case = observe_case
    with contextlib.redirect_stdout(io.StringIO()) as captured:
        # Reuse the existing trusted isolation checks and fixture execution.
        worker(module, job)
    batch = json.loads(captured.getvalue())
    if set(results) != {row["case_id"] for row in batch["rows"]}:
        raise ValueError("Live callback did not score every replayed fixture")
    print(json.dumps(dict(batch, results=results), ensure_ascii=True))


def context_metrics(offline, contextual):
    counts = dict(known_recovered=0, known_regressed=0, unknown_recovered=0, unknown_regressed=0,
                  changed_decisions=0, authorized_cases=0, cases_with_local_observation=0)
    for before, after in zip(offline, contextual, strict=True):
        if (before["id"], before["expected"]) != (after["id"], after["expected"]):
            raise ValueError("Context comparison paired different observations")
        expected, old, new = before["expected"], before["selected"], after["selected"]
        kind = "unknown" if expected == "__unknown__" else "known"
        target = None if kind == "unknown" else expected
        counts["changed_decisions"] += old != new
        counts[f"{kind}_recovered"] += old != target and new == target
        counts[f"{kind}_regressed"] += old == target and new != target
        counts["authorized_cases"] += after["authorized"]
        counts["cases_with_local_observation"] += after["local_observation"] is not None
    return counts


def read_dependencies(args, dataset_digest):
    from compare_intelligence import require_disjoint
    from independent_dataset import CONTROLLED, audit, load_for_evaluation
    rows, _ = load_for_evaluation(args.reviewed_split, CONTROLLED, dataset_digest)
    if not rows or any(row["split"] != "validation" for row in rows):
        raise ValueError("Live replay requires a frozen, validation-only controlled suite")
    readiness = audit(rows, evidence_class=CONTROLLED)

    for source, pin in args.reference:
        ref, _ = load_for_evaluation(Path(source), CONTROLLED, pin)
        audit(ref, evidence_class=CONTROLLED)
        require_disjoint(ref, rows)
    return rows, readiness


def evaluate(args):
    from compare_intelligence import comparison_metrics, diagnostic
    from review_dataset import write_new
    from validate_reviewed import sha256

    rows, readiness = read_dependencies(args, args.dataset_sha256)
    collection_digest = sha256(args.collection)
    collection = json.loads(args.collection.read_bytes())
    if collection["retained"] != len(rows):
        raise ValueError("Collection report does not describe the frozen contextual suite")
    image = collection["image"]
    for path, expected in collection["fixture_sources"].items():
        if Path(path).name != path or sha256(HERE / path) != expected:
            raise ValueError("Fixture source differs from the pre-evaluation collection")

    modules, mounted_modules = collection_modules(collection)
    worker_script = Path(__file__).resolve()
    worker_digest = sha256(worker_script)
    binary = args.binary.resolve(strict=True)
    baseline = args.baseline_binary.resolve(strict=True) if args.baseline_binary else None
    binaries = {"candidate": binary}
    if baseline:
        binaries["baseline"] = baseline
    hashes = {name: sha256(path) for name, path in binaries.items()}
    frozen = {row["id"]: frozen_projection(row) for row in rows}
    duplicates = {entry["duplicate"]: entry["evidence"] for entry in collection["duplicates"]}
    if (len(duplicates) != len(collection["duplicates"]) or duplicates.keys() & frozen.keys()
            or collection["executed"] != len(frozen) + len(duplicates)
            or any(key != row["id"] for key, row in duplicates.items())):
        raise ValueError("Collection report has inconsistent duplicate evidence")
    expected = frozen | {key: frozen_projection(row) for key, row in duplicates.items()}
    jobs = [(module, idx) for module in modules for idx in range(len(fixture_functions(module)))]
    command = docker_command(image, mounted_modules)
    command = [
        *command[:-3], "--interactive", "--pull=never",
        "--mount", f"type=bind,src={worker_script},dst=/lab/compare_context.py,readonly",
    ]
    if args.cpuset_cpus:
        command.append(f"--cpuset-cpus={args.cpuset_cpus}")
    for name, path in binaries.items():
        command.extend(["--mount", f"type=bind,src={path},dst=/tools/{name},readonly"])
    command += ["--entrypoint=/usr/bin/python3", image, "/lab/compare_context.py", "--worker"]

    def run(job):
        module, index = job
        result = subprocess.run([*command, module, str(index)], input=json.dumps(expected),
                                text=True, capture_output=True, timeout=180, check=False)
        if result.returncode or len(result.stdout) > MAX_BATCH_OUTPUT:
            raise ValueError(f"Isolated evaluation failed for {module} batch {index}: {result.stderr[-4096:]}")
        return json.loads(result.stdout)

    with ThreadPoolExecutor(max_workers=args.workers) as pool:
        batches = list(pool.map(run, jobs))
    if not all(batch["distribution"] == batches[0]["distribution"] and
               batch["kernel"] == batches[0]["kernel"] for batch in batches):
        raise ValueError("Live workers ran in inconsistent environments")

    observations = [row for batch in batches for row in batch["rows"]]
    replay, _ = assemble(observations, batches[0]["distribution"], image, batches[0]["kernel"])
    if {r["id"]: r for r in replay} != {r["id"]: r for r in rows}:
        raise ValueError("Live reassembly did not match all frozen evidence records")
    results = {key: value for batch in batches for key, value in batch["results"].items()}
    if set(results) != set(expected) or len(observations) != len(results):
        raise ValueError("Live replay did not cover exactly the pre-evaluation fixture set")

    modes = ("stderr_only", "context", "baseline") if baseline else ("stderr_only", "context")
    outcomes = {mode: [] for mode in modes}
    for row in rows:
        case_id = row["id"]
        authorized = row["execution_evidence"].get("context_root") is not None
        for mode in modes:
            observed = results[case_id][mode]
            report = observed["report"]
            selected, reason = diagnostic("C", report)
            local = report.get("local_observation")
            if (local is not None and (not authorized or mode != "context"
                                       or local.get("historical") is not False)):
                raise ValueError(f"Unapproved or historical context claim for {case_id}")
            outcomes[mode].append(dict(id=case_id, family=row["group"], domain=row["domain"],
                                       expected=row["expected"], selected=selected, reason=reason,
                                       elapsed_ms=observed["elapsed_ms"], authorized=authorized,
                                       local_observation=local))
    if (sha256(args.reviewed_split) != args.dataset_sha256 or sha256(args.collection) != collection_digest
            or sha256(worker_script) != worker_digest
            or any(sha256(path) != hashes[name] for name, path in binaries.items())
            or any(sha256(HERE / name) != pin for name, pin in collection["fixture_sources"].items())):
        raise ValueError("A frozen comparison input changed during evaluation")

    metrics = {mode: comparison_metrics(values) for mode, values in outcomes.items()}
    context_ms = sorted(row["elapsed_ms"] for row in outcomes["context"] if row["authorized"])
    offline_ms = sorted(row["elapsed_ms"] for row in outcomes["stderr_only"] if row["authorized"])
    context_cost = {
        name: values[math.ceil(len(values) * .95) - 1] if values else None
        for name, values in (("context_p95_ms", context_ms), ("stderr_only_p95_ms", offline_ms))
    }
    passed = (metrics["context"]["accuracy_targets_met"]
              and readiness["coverage"]["engine_scope_gate_met"]
              and metrics["context"]["counts"].get("known", 0) >= 60
              and metrics["context"]["counts"].get("unknown", 0) >= 60)
    result = dict(schema_version=1, evidence_class="controlled-execution", dataset_sha256=args.dataset_sha256,
                  collection_sha256=collection_digest, evaluator_sha256=worker_digest,
                  fixture_image=image, binaries=hashes, worker_cpuset=args.cpuset_cpus,
                  reference_pins=[pin for _, pin in args.reference], metrics=metrics, outcomes=outcomes,
                  context_comparison=context_metrics(outcomes["stderr_only"], outcomes["context"]),
                  authorized_process_latency=context_cost, coverage=readiness["coverage"],
                  controlled_accuracy_targets_met=passed, unsupported_cause_confirmations=0,
                  automatic_repairs=0, production_overrides=0, independent_field_validation=False,
                  production_approved=False)
    write_new(args.output, result)
    return 0 if passed else 1


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reviewed-split", type=Path)
    parser.add_argument("--dataset-sha256")
    parser.add_argument("--collection", type=Path)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--baseline-binary", type=Path)
    parser.add_argument("--reference", nargs=2, action="append", default=[], metavar=("DATASET", "SHA256"))
    parser.add_argument("--workers", type=int, default=4, choices=range(1, 9))
    parser.add_argument("--cpuset-cpus", help="Restrict replay workers to these Docker CPUs")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--worker", nargs=2, help=argparse.SUPPRESS)
    args = parser.parse_args(argv)
    if args.worker:
        evaluate_worker(args.worker[0], int(args.worker[1]))
        return 0
    if not all((args.reviewed_split, args.dataset_sha256, args.collection, args.binary,
                args.reference, args.output)):
        parser.error("Supply the frozen dataset and checksum, its collection report, candidate,"
                     " prior scored --reference data and its checksum, and a new output path")
    if args.cpuset_cpus and not re.fullmatch(r"[0-9]+(?:-[0-9]+)?(?:,[0-9]+(?:-[0-9]+)?)*", args.cpuset_cpus):
        parser.error("--cpuset-cpus requires a comma-separated list of CPUs or ranges")
    if args.output.exists():
        parser.error("Evaluation output must be a new file")
    return evaluate(args)


if __name__ == "__main__":
    raise SystemExit(main())
