#!/usr/bin/env python3
"""Offline regression tests for dataset review and model training isolation."""
import tempfile
import unittest
from pathlib import Path
import json
import independent_dataset as dataset
import train_expanded as train
import calibrate_ood as ood


def controlled_row(**changes):
    row = dict(id="fixture-001", program="git", text="fatal: not a git repository: /fixture",
               expected="git.repository_missing", split="validation", group="outside-repository",
               domain="git", exit_status=128, provenance="controlled_execution",
               review_state="fixture_verified", confirmed_cause=True,
               execution_evidence=dict(executable="/usr/bin/git", arguments=["status"],
                                       environment=dict(image_id="sha256:" + "a" * 64, network="none",
                                                        isolation="docker"),
                                       distribution=dict(id="debian", version_id="12", pretty_name="Debian 12"),
                                       executable_version="git version 2.39",
                                       preconditions=["workdir has no Git metadata"],
                                       justification="Git status requires an existing repository"))
    row.update(changes)
    row["execution_evidence"]["sha256"] = dataset.fingerprint(row)
    return row


class ControlledExecutionTests(unittest.TestCase):
    def test_controlled_dataset_requires_exact_frozen_digest(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "controlled.json"
            path.write_text(json.dumps([controlled_row()]))
            with self.assertRaisesRegex(ValueError, "frozen"):
                dataset.load_for_evaluation(path, "controlled-execution")
            with self.assertRaisesRegex(ValueError, "differs"):
                dataset.load_for_evaluation(path, "controlled-execution", "a" * 64)

    def test_controlled_feature_identical_observations_cannot_cross_partitions(self):
        text = "git: unusual failure " + "same " * 512
        row = controlled_row(text=text + " first suffix")
        variant = controlled_row(id="fixture-002", split="train", group="independent-family",
                                 text=text + " second suffix")
        entries = [{"id": row["expected"], "programs": [row["program"]]}]
        with self.assertRaisesRegex(ValueError, "Feature-identical"):
            train.reviewed(None, entries, evidence_class="controlled-execution", raw_rows=[row, variant])

    def test_controlled_evidence_cannot_masquerade_as_field_review(self):
        row = controlled_row()
        self.assertFalse(dataset.audit([row], evidence_class="controlled-execution")["production_approved"])
        with self.assertRaisesRegex(ValueError, "field"):
            dataset.audit([dict(row, review_state="reviewed", confirmed_cause=False)])

    def test_controlled_evidence_binds_partition_and_stderr(self):
        row = controlled_row()
        for key, value in (("split", "train"), ("text", "different error")):
            with self.subTest(key=key), self.assertRaisesRegex(ValueError, "checksum"):
                dataset.audit([dict(row, **{key: value})], evidence_class="controlled-execution")

    def test_controlled_fixture_family_is_reserved_to_one_partition(self):
        held = controlled_row()
        train = controlled_row(id="fixture-002", split="train", text="Git failure outside a repository")
        with self.assertRaisesRegex(ValueError, "Group leakage"):
            dataset.audit([held, train], evidence_class="controlled-execution")
import mine_hard_negatives as mining
import numpy as np
import manage_field_review as field

class DatasetTests(unittest.TestCase):
    def test_public_source_is_fingerprinted_and_preserved_in_review(self):
        row = self.row("curl reported a previously unseen diagnostic")
        row["source_evidence"] = {
            "url": "https://github.com/curl/curl/issues/123",
            "platform": "Linux",
            "exit_status_basis": "reported_exit_status",
            "reuse_basis": "program_generated_excerpt",
        }
        item, = dataset.prepare([row])
        self.assertEqual(item["record"]["provenance"], "public_report_sanitized_observation")
        self.assertEqual(dataset.split([item]), [])
        item.update(decision="approve", reviewed_label=dataset.UNKNOWN, partition="train")
        actual, = dataset.split([item])
        self.assertEqual(actual["source_evidence"], row["source_evidence"])
        item["record"]["source_evidence"]["platform"] = "Changed"
        with self.assertRaisesRegex(ValueError, "changed"):
            dataset.split([item])

    def test_report_cannot_cross_partitions_under_different_groups(self):
        evidence = {
            "url": "https://github.com/curl/curl/issues/123",
            "platform": "Linux",
            "exit_status_basis": "reported_exit_status",
            "reuse_basis": "program_generated_excerpt",
        }
        rows = [
            dict(self.row("different failure " + part, part), source_evidence=evidence)
            for part in ("train", "validation")
        ]
        items = dataset.prepare(rows)
        for item, part in zip(items, ("train", "validation")):
            item.update(decision="approve", reviewed_label=dataset.UNKNOWN, partition=part)
        with self.assertRaisesRegex(ValueError, "Source report leakage"):
            dataset.split(items)
        # Training also receives exported splits from callers.
        split = [dataset.split([item])[0] for item in items]
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "split.json"
            path.write_text(json.dumps(split))
            with self.assertRaisesRegex(ValueError, "Source report leakage"):
                train.reviewed(path, [])

    def row(self,text,group="fixture-1"):
        return dict(program="git",text=text,exit_status=1,proposed_label=None,source_group=group)

    def test_explicit_review_required(self):
        items=dataset.prepare([self.row("unfamiliar failure")])
        self.assertEqual(dataset.split(items),[])
        items[0].update(decision="approve",reviewed_label="__unknown__",partition="validation")
        rows=dataset.split(items)
        self.assertEqual(rows[0]["expected"],"__unknown__")
        self.assertFalse(dataset.audit(rows)["minimum_sample_gate_met"])

    def test_source_group_cannot_cross_partitions(self):
        items=dataset.prepare([self.row("failure alpha"),self.row("failure beta")])
        for item,part in zip(items,("train","validation")):
            item.update(decision="approve",reviewed_label="__unknown__",partition=part)
        with self.assertRaises(ValueError): dataset.split(items)

    def test_modified_review_rejected(self):
        items=dataset.prepare([self.row("failure alpha")])
        items[0]["record"]["text"]="changed"
        with self.assertRaises(ValueError): dataset.split(items)

    def test_private_content_rejected(self):
        with self.assertRaises(ValueError): dataset.prepare([self.row("token=private-fixture")])

    def test_feature_identical_cross_partition_rejected(self):
        entries=[dict(id="git.repository_missing",programs=["git"])]
        rows=[]
        for text,part in [("fatal: not a git repository","train"),("fatal not a git repository!","validation")]:
            rows.append(dict(program="git",text=text,expected="git.repository_missing",split=part,
                             group=part,review_state="reviewed",confirmed_cause=False,exit_status=1))
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"rows.json"
            path.write_text(json.dumps(rows))
            with self.assertRaisesRegex(ValueError,"Feature-identical"):
                train.reviewed(path,entries)

class FieldReviewTests(unittest.TestCase):
    def row(self,text,group):
        return dict(program="git",text=text,exit_status=1,proposed_label=None,source_group=group)

    def test_merge_preserves_decisions_and_leaves_new_items_pending(self):
        a=self.row("unfamiliar failure alpha","incident-a")
        b=self.row("unfamiliar failure beta","incident-b")
        old=field.merge([a])
        old[0].update(decision="approve",reviewed_label=dataset.UNKNOWN,
                      reviewed_domain="git",partition="validation")
        merged=field.merge([a,b],old)
        self.assertEqual(merged[0],old[0])
        self.assertEqual(merged[1]["decision"],"pending")
        self.assertIsNone(merged[1]["partition"])
        report=field.summarize(merged)
        self.assertEqual(report["decisions"],dict(pending=1,approve=1,reject=0))
        self.assertEqual(report["per_domain"]["git"]["approved_shortfall"],99)
        self.assertEqual(report["per_domain"]["unassigned"]["pending"],1)

    def test_missing_previous_observation_is_not_silently_discarded(self):
        a=self.row("unfamiliar failure alpha","incident-a")
        b=self.row("unfamiliar failure beta","incident-b")
        with self.assertRaisesRegex(ValueError,"refusing to discard"):
            field.merge([b],field.merge([a]))

    def test_duplicate_reviewed_observation_rejected_even_in_one_partition(self):
        items=field.merge([self.row("unfamiliar failure alpha","incident-a")])
        items[0].update(decision="approve",reviewed_label=dataset.UNKNOWN,partition="train")
        rows=dataset.split(items)
        with self.assertRaisesRegex(ValueError,"Duplicate reviewed observation"):
            dataset.audit(rows+rows)

class TrainingCoverageTests(unittest.TestCase):
    def test_every_catalog_class_has_a_positive_training_example(self):
        data = train.ROOT / "benchmarks/diagnosis/data"
        entries = train.read_json(data / "knowledge-draft-v2.json")["entries"]
        signatures = train.read_json(train.ROOT / "knowledge/draft-signatures-v1.json")["entries"]
        examples = train.read_json(data / "expanded-training-examples.json")
        rows = train.build(entries, {signature["id"]: signature for signature in signatures}, examples)
        positive_labels = {label for _, _, label, assertion in rows.values() if assertion == 1}
        self.assertEqual(positive_labels, {entry["id"] for entry in entries})


class CalibrationTests(unittest.TestCase):
    def test_zero_vector_and_missing_gate_abstain(self):
        self.assertIsNone(ood.unit(np.zeros(32)))
        self.assertFalse(ood.accepted(("x","x",.99,.99,.99,.99,True),None))

    def test_insufficient_class_evidence_abstains(self):
        self.assertEqual(ood.calibrate([("x","x",.99,.99,.99,.99,True)]*19),{})

    def test_distance_rejects_high_confidence_unknown(self):
        positive=("x","x",.99,.98,.99,.98,True)
        negative=("__unknown__","x",.99,.98,.99,.40,True)
        gates=ood.calibrate([positive]*20+[negative]*60)
        self.assertIn("x",gates)
        self.assertTrue(ood.accepted(positive,gates["x"]))
        self.assertFalse(ood.accepted(negative,gates["x"]))
        report=ood.measure([positive,negative],gates)
        self.assertEqual(report["known_accuracy"],1)
        self.assertEqual(report["unknown_false_acceptance"],0)

    def test_indistinguishable_negatives_withhold_gate(self):
        self.assertEqual(ood.calibrate([("x","x",.99,.98,.99,.98,True)]*20+
            [("__unknown__","x",.99,.98,.99,.98,True)]*60),{})

    def test_mining_never_accepts_validation(self):
        with self.assertRaises(ValueError):
            mining.mine([dict(id="a",split="validation",expected="__unknown__")],
                        [("__unknown__","x",.99,.98,.99,True)],10)

    def test_mining_ranks_highest_confidence_first(self):
        rows=[dict(id=i,split="train",expected="__unknown__") for i in ("a","b")]
        pred=[("__unknown__","x",.7,.4,.8,True),("__unknown__","y",.99,.9,.9,True)]
        self.assertEqual(mining.mine(rows,pred,1)[0]["id"],"b")

if __name__=="__main__":
    unittest.main()
