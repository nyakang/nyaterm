from __future__ import annotations

import copy
import hashlib
from pathlib import Path
import stat
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
import release_recovery


class ReleaseRecoveryTests(unittest.TestCase):
    def setUp(self) -> None:
        self.run = {"id": 123, "workflow_id": 45, "status": "completed",
                    "conclusion": "cancelled", "head_sha": "a" * 40}
        self.artifacts = [
            {"id": index, "name": name, "expired": False, "size_in_bytes": 10,
             "digest": "sha256:" + "b" * 64,
             "workflow_run": {"id": 123, "head_sha": "a" * 40}}
            for index, name in enumerate(sorted(release_recovery.RAW_ARTIFACTS), 1)
        ]
        self.jobs = [{"name": name, "conclusion": "success"} for name in release_recovery.TEST_JOBS]
        self.jobs.insert(0, {"name": "Preflight", "conclusion": "success"})

    def select(self):
        return release_recovery.select(self.run, 45, self.artifacts, self.jobs)

    def test_cancelled_build_cleanup_does_not_discard_uploaded_packages(self):
        self.jobs.append({"name": "package / Package macos-x64", "conclusion": "cancelled"})
        self.assertEqual(self.select(), ("raw", self.artifacts))

    def test_signed_candidate_is_preferred_without_requiring_original_test_jobs(self):
        candidate = {"name": "release-candidate", "expired": False}
        self.artifacts.append(candidate)
        self.jobs.clear()
        self.assertEqual(self.select(), ("signed", [candidate]))

    def test_expired_or_duplicate_candidate_does_not_fall_back_to_raw(self):
        for candidates in (
            [{"name": "release-candidate", "expired": True}],
            [{"name": "release-candidate", "expired": False}] * 2,
        ):
            with self.subTest(candidates=candidates), self.assertRaisesRegex(ValueError, "signed candidate"):
                release_recovery.select(self.run, 45, self.artifacts + candidates, self.jobs)

    def test_rejects_active_or_unrelated_workflow_runs(self):
        for changes in ({"workflow_id": 46}, {"status": "in_progress"}):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                release_recovery.select(self.run | changes, 45, self.artifacts, self.jobs)

    def test_all_required_tests_must_have_succeeded(self):
        for conclusion in ("failure", "cancelled", "skipped", None):
            with self.subTest(conclusion=conclusion), self.assertRaisesRegex(ValueError, "test jobs"):
                jobs = copy.deepcopy(self.jobs)
                jobs[1]["conclusion"] = conclusion
                release_recovery.select(self.run, 45, self.artifacts, jobs)
        for jobs in (self.jobs[:-1], self.jobs + self.jobs[1:2],
                     self.jobs + [{"name": "test / New platform", "conclusion": "failure"}]):
            with self.assertRaisesRegex(ValueError, "test jobs"):
                release_recovery.select(self.run, 45, self.artifacts, jobs)

    def test_source_preflight_must_have_succeeded(self):
        self.jobs[0]["conclusion"] = "failure"
        with self.assertRaisesRegex(ValueError, "Preflight"):
            self.select()
        self.jobs.pop(0)
        with self.assertRaisesRegex(ValueError, "Preflight"):
            self.select()

    def test_rejects_missing_duplicate_and_unexpected_raw_artifacts(self):
        for artifacts in (self.artifacts[:-1], self.artifacts + self.artifacts[:1],
                          self.artifacts + [self.artifacts[0] | {"name": "NyaTerm-unexpected"}]):
            with self.assertRaisesRegex(ValueError, "inventory"):
                release_recovery.select(self.run, 45, artifacts, self.jobs)

    def test_repair_requires_original_tested_push_and_complete_pairs(self):
        run = self.run | {"event": "push"}
        missing = ["macos-x64", "linux-arm64-glibc231"]
        keep = [a for a in self.artifacts if a["name"].split("-", 1)[1] not in missing]
        def select(items, origin=run, jobs=self.jobs):
            return release_recovery.select(origin, 45, items, jobs, repair_sha=run["head_sha"])

        self.assertEqual(select(keep), ("repair", keep))
        self.assertEqual(select(self.artifacts)[0], "raw")
        self.assertEqual(release_recovery.missing_platforms(keep), missing)
        self.assertEqual(release_recovery.matrices(missing), {"native": ["macos-x64"], "focal": ["arm64"]})
        for items in ([], keep[1:], keep[:-1], keep + keep[:1], keep[:-1] + [keep[-1] | {"expired": True}]):
            with self.assertRaises(ValueError):
                select(items)
        for change in ({"event": "workflow_dispatch"}, {"head_sha": "b" * 40}):
            with self.assertRaisesRegex(ValueError, "original tag"):
                select(keep, run | change)
        with self.assertRaisesRegex(ValueError, "test jobs"):
            select(keep, jobs=self.jobs[:-1])

    def test_rejects_expired_empty_unhashed_and_foreign_artifacts(self):
        for changes in (
            {"expired": True}, {"size_in_bytes": 0}, {"digest": None}, {"digest": "sha256:invalid"},
            {"workflow_run": {"id": 456, "head_sha": "a" * 40}},
            {"workflow_run": {"id": 123, "head_sha": "b" * 40}},
        ):
            with self.subTest(changes=changes), self.assertRaises(ValueError):
                artifacts = copy.deepcopy(self.artifacts)
                artifacts[0].update(changes)
                release_recovery.select(self.run, 45, artifacts, self.jobs)

    def test_unrelated_diagnostics_do_not_change_inventory(self):
        self.artifacts.append({"name": "rust-tests-linux-x64-2"})
        mode, artifacts = self.select()
        self.assertEqual(mode, "raw")
        self.assertEqual(len(artifacts), 16)

    def test_artifact_and_job_lists_are_paginated(self):
        with patch.object(release_recovery, "api", side_effect=[
            {"jobs": [{"id": i} for i in range(100)]}, {"jobs": [{"id": 100}]},
        ]) as api:
            self.assertEqual(len(release_recovery.pages("runs/123/jobs?filter=latest", "jobs")), 101)
        self.assertEqual(api.call_args_list[1].args, ("runs/123/jobs?filter=latest&per_page=100&page=2",))

    def test_invalid_run_ids_are_rejected_before_api_calls(self):
        for run_id in ("0", "-1", "123/../../", "abc"):
            with self.subTest(run_id=run_id), patch.object(release_recovery, "api") as api:
                with self.assertRaises(ValueError):
                    release_recovery.resolve("owner/repo", run_id)
                api.assert_not_called()


class RecoveryArchiveTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.archive = self.root / "artifact.zip"
        self.destination = self.root / "dist"

    def archive_with(self, name, content=b"package"):
        with zipfile.ZipFile(self.archive, "w") as archive:
            archive.writestr(name, content)
        return "sha256:" + hashlib.sha256(self.archive.read_bytes()).hexdigest()

    def test_matching_digest_extracts_original_bytes(self):
        digest = self.archive_with("package.zip")
        release_recovery.extract_verified(self.archive, digest, self.destination)
        self.assertEqual((self.destination / "package.zip").read_bytes(), b"package")

    def test_digest_mismatch_extracts_nothing(self):
        self.archive_with("package.zip")
        with self.assertRaisesRegex(ValueError, "SHA256 mismatch"):
            release_recovery.extract_verified(self.archive, "sha256:" + "0" * 64, self.destination)
        self.assertFalse(self.destination.exists())

    def test_unsafe_paths_are_rejected(self):
        for name in ("../outside", "/absolute", "folder/file", "folder\\file", "C:drive", "folder/"):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, "unsafe"):
                digest = self.archive_with(name)
                release_recovery.extract_verified(self.archive, digest, self.destination)
        self.assertFalse(self.destination.exists())

    def test_symlink_is_rejected(self):
        member = zipfile.ZipInfo("link")
        member.external_attr = (stat.S_IFLNK | 0o777) << 16
        digest = self.archive_with(member, b"../outside")
        with self.assertRaisesRegex(ValueError, "unsafe"):
            release_recovery.extract_verified(self.archive, digest, self.destination)

    def test_cross_artifact_collision_cannot_overwrite_a_package(self):
        digest = self.archive_with("package.zip")
        release_recovery.extract_verified(self.archive, digest, self.destination)
        digest = self.archive_with("package.zip", b"replacement")
        with self.assertRaisesRegex(ValueError, "duplicate"):
            release_recovery.extract_verified(self.archive, digest, self.destination)
        self.assertEqual((self.destination / "package.zip").read_bytes(), b"package")


if __name__ == "__main__":
    unittest.main()
