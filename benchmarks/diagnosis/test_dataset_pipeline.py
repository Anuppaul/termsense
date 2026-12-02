#!/usr/bin/env python3
"""Offline regression tests for dataset review and model training isolation."""
import tempfile
import unittest
from pathlib import Path
import json
import independent_dataset as dataset
import train_expanded as train
import calibrate_ood as ood
import mine_hard_negatives as mining
import numpy as np

class DatasetTests(unittest.TestCase):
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
