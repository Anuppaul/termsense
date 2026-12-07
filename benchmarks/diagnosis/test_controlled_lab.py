import unittest

from controlled_lab import assemble, docker_command
from review_dataset import fingerprint


def observation(case_id="case-a", group="family-a", split="train", stderr="failure alpha"):
    return dict(case_id=case_id, group=group, split=split, domain="git",
                expected="git.repository_missing", program="git", executable="/usr/bin/git",
                arguments=["status"], executable_version="git version 2",
                preconditions=["working directory is outside a repository"],
                justification="repository absence checked before command",
                exit_status=128, stderr=stderr)


class ControlledLabTests(unittest.TestCase):
    def test_evidence_binds_captured_bytes_and_partition(self):
        distribution = dict(id="debian", version_id="12", pretty_name="Debian 12")
        image = "sha256:" + "f" * 64
        raw = observation(stderr="failure alpha\n")
        rows, duplicates = assemble([raw], distribution, image)
        row = rows[0]
        self.assertFalse(duplicates)
        self.assertEqual(row["text"], raw["stderr"])
        self.assertEqual(row["id"], raw["case_id"])
        self.assertEqual(row["review_state"], "fixture_verified")
        self.assertEqual(row["execution_evidence"]["distribution"], distribution)
        self.assertEqual(row["execution_evidence"]["environment"]["image_id"], image)
        checksum = row["execution_evidence"].pop("sha256")
        self.assertEqual(checksum, fingerprint(row))

    def test_shared_family_or_diagnostic_cannot_cross_partitions(self):
        distribution = dict(id="debian", version_id="12", pretty_name="Debian 12")
        image = "sha256:" + "f" * 64
        for other in (observation("case-b", "family-a", "validation", "different"),
                      observation("case-c", "family-c", "validation", "failure alpha")):
            with self.subTest(other=other), self.assertRaises(ValueError):
                assemble([observation(), other], distribution, image)

    def test_deduplicated_cases_retain_actual_execution_evidence(self):
        distribution = dict(id="debian", version_id="12", pretty_name="Debian 12")
        rows, duplicates = assemble([observation(), observation("case-b")], distribution, "sha256:" + "f" * 64)
        self.assertEqual(len(rows), 1)
        self.assertEqual(duplicates[0]["evidence"]["text"], "failure alpha")
        self.assertEqual(duplicates[0]["evidence"]["id"], "case-b")

    def test_container_command_is_offline_and_unprivileged(self):
        command = docker_command("sha256:" + "f" * 64)
        for flag in ("--network=none", "--read-only", "--user=65534:65534",
                     "--cap-drop=ALL", "--security-opt=no-new-privileges"):
            self.assertIn(flag, command)
        self.assertFalse(any("docker.sock" in arg for arg in command))
