"""Regression coverage for fixture replay and context scoring."""

import io
import json
import tempfile
import unittest
from contextlib import redirect_stdout
from types import SimpleNamespace
from unittest.mock import patch
from pathlib import Path

import compare_context
from compare_context import (
    context_command, context_metrics, evaluate_worker, frozen_projection, raw_projection, verify_replay,
)


def row():
    return dict(id="case", group="family", domain="storage", split="validation",
                program="lsblk", expected="storage.device_missing", exit_status=32,
                text="lsblk: absent: not a block device\n",
                execution_evidence=dict(executable="/usr/bin/lsblk", executable_version="2.38",
                                        arguments=["--", "absent"], context_root="/tmp/scope",
                                        environment={"cwd": "/tmp/scope"},
                                        preconditions=["directory verified"], justification="absent"))


def replay():
    return dict(case_id="case", group="family", domain="storage", split="validation",
                program="lsblk", expected="storage.device_missing", exit_status=32,
                stderr="lsblk: absent: not a block device\n", executable="/usr/bin/lsblk",
                executable_version="2.38", arguments=["--", "absent"], context_root="/tmp/scope",
                cwd="/tmp/scope", preconditions=["directory verified"], justification="absent")


class ContextComparisonTests(unittest.TestCase):
    def test_fixture_replay_is_bound_to_frozen_evidence(self):
        raw, frozen = replay(), row()
        pin = frozen_projection(frozen)
        self.assertEqual(raw_projection(raw), pin)
        verify_replay(raw, {"case": pin})
        for field, value in (("stderr", "different message"), ("exit_status", 1),
                             ("context_root", "/tmp/other"), ("arguments", ["changed"]),
                             ("expected", "__unknown__"), ("cwd", "/tmp/other")):
            with self.subTest(field=field), self.assertRaisesRegex(ValueError, "frozen"):
                verify_replay(dict(raw, **{field: value}), {"case": pin})

    def test_scope_is_only_used_for_the_authorized_context_run(self):
        case = replay()
        binary = Path("/candidate")
        command = ["/candidate", "interpret", "lsblk", "--status", "32", "--arg=--", "--arg=absent"]
        self.assertEqual(context_command(binary, case, contextual=False), command)
        self.assertEqual(context_command(binary, case, contextual=True),
                         [*command, "--context-root", "/tmp/scope"])
        del case["context_root"]
        self.assertEqual(context_command(binary, case, contextual=True), command)

    def test_context_deltas_separate_new_successes_from_regressions(self):
        offline = [
            dict(id="a", expected="storage.device_missing", selected=None, authorized=True),
            dict(id="b", expected="storage.device_missing", selected="storage.device_missing", authorized=True),
            dict(id="c", expected="__unknown__", selected=None, authorized=False),
        ]
        live = [dict(offline[0], selected="storage.device_missing", local_observation={"state": "missing"}),
                dict(offline[1], selected=None, local_observation={"state": "regular"}),
                dict(offline[2], local_observation=None)]
        result = context_metrics(offline, live)
        self.assertEqual(result["known_recovered"], 1)
        self.assertEqual(result["known_regressed"], 1)
        self.assertEqual(result["changed_decisions"], 2)
        self.assertEqual(result["authorized_cases"], 2)
        self.assertEqual(result["cases_with_local_observation"], 2)


    def test_accuracy_suite_mounts_the_frozen_context_fixture_dependency(self):
        collection = {"suite": "accuracy", "fixture_sources": {
            "controlled_lab.py": "hash", "controlled_context_fixtures.py": "hash",
            "controlled_fixtures.py": "hash", "controlled_service_fixtures.py": "hash",
            "controlled_accuracy_fixtures.py": "hash"}}
        selected, mounted = compare_context.collection_modules(collection)
        self.assertEqual(selected, ("controlled_accuracy_fixtures",))
        self.assertIn("controlled_context_fixtures", mounted)
        self.assertNotIn("controlled_lab", mounted)
        with self.assertRaisesRegex(ValueError, "suite"):
            compare_context.collection_modules(dict(collection, suite="original"))

    def test_worker_scores_before_the_verified_fixture_is_removed(self):
        fixture = SimpleNamespace()
        raw = replay()
        with tempfile.TemporaryDirectory() as folder:
            target = Path(folder) / "fixture-state"

            def trusted_worker(module, job):
                target.touch()
                fixture.observe_case(raw)
                target.unlink()
                print(json.dumps({"rows": [raw], "kernel": "verified", "distribution": {}}))

            def scorer(observation, modes):
                self.assertTrue(target.is_file())
                self.assertEqual(observation, raw)
                return {"scored": True}

            frozen = io.StringIO(json.dumps({"case": raw_projection(raw)}))
            output = io.StringIO()
            with patch.dict("compare_context.SUITES", {"context": ("fixture",)}), \
                 patch.object(compare_context, "importlib", SimpleNamespace(import_module=lambda _: fixture)), \
                 patch("compare_context.worker", side_effect=trusted_worker), \
                 patch("compare_context.score_live_case", side_effect=scorer), \
                 patch("compare_context.sys.stdin", frozen), redirect_stdout(output):
                evaluate_worker("fixture", 0)
            self.assertFalse(target.exists())
            self.assertEqual(json.loads(output.getvalue())["results"], {"case": {"scored": True}})
