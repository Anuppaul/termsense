#!/usr/bin/env python3
"""Offline regression tests for dataset review and model training isolation."""
import tempfile
import unittest
from pathlib import Path
import json
import independent_dataset as dataset
import train_expanded as train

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

if __name__=="__main__":
    unittest.main()
