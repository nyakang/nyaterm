"""Tests for exact-SHA Rust test-run resolution used by releases."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path
from unittest import mock


RELEASE_SCRIPTS = Path(__file__).resolve().parents[1] / "release"
sys.path.insert(0, str(RELEASE_SCRIPTS))

import resolve_test_run  # noqa: E402


SOURCE_SHA = "a" * 40
EXPECTED_NAMES = sorted(resolve_test_run.EXPECTED_JOBS)


def successful_jobs(*, omit: str | None = None, failed: str | None = None) -> dict:
    jobs = []
    for name in EXPECTED_NAMES:
        if name == omit:
            continue
        jobs.append({"name": name, "conclusion": "failure" if name == failed else "success"})
    return {"jobs": jobs}


def successful_run(run_id: int = 123, **overrides: object) -> dict:
    run = {
        "id": run_id,
        "path": resolve_test_run.EXPECTED_WORKFLOW,
        "status": "completed",
        "conclusion": "success",
        "head_sha": SOURCE_SHA,
        "created_at": "2026-12-28T00:00:00Z",
    }
    run.update(overrides)
    return run


class ResolveTestRunTests(unittest.TestCase):
    def test_explicit_successful_run_is_reused(self) -> None:
        responses = {
            f"repos/nyakang/nyaterm/actions/runs/123": successful_run(),
            "repos/nyakang/nyaterm/actions/runs/123/jobs?filter=latest&per_page=100": successful_jobs(),
        }
        with mock.patch.object(resolve_test_run, "gh_api", side_effect=responses.__getitem__):
            self.assertEqual(
                resolve_test_run.resolve("nyakang/nyaterm", SOURCE_SHA, "123"),
                {"tested_run_id": "123", "tests_reused": "true", "tested_run_source": "explicit"},
            )

    def test_explicit_run_rejects_wrong_workflow(self) -> None:
        run = successful_run(path=".github/workflows/main.yml")
        with mock.patch.object(resolve_test_run, "gh_api", return_value=run), self.assertRaisesRegex(
            ValueError, "rust.yml"
        ):
            resolve_test_run.resolve("nyakang/nyaterm", SOURCE_SHA, "123")

    def test_explicit_run_rejects_wrong_sha(self) -> None:
        run = successful_run(head_sha="b" * 40)
        with mock.patch.object(resolve_test_run, "gh_api", return_value=run), self.assertRaisesRegex(
            ValueError, "SHA"
        ):
            resolve_test_run.resolve("nyakang/nyaterm", SOURCE_SHA, "123")

    def test_explicit_run_rejects_failed_or_cancelled_run(self) -> None:
        for status, conclusion in (("completed", "failure"), ("completed", "cancelled"), ("in_progress", None)):
            with self.subTest(status=status, conclusion=conclusion):
                run = successful_run(status=status, conclusion=conclusion)
                with mock.patch.object(resolve_test_run, "gh_api", return_value=run), self.assertRaisesRegex(
                    ValueError, "successfully"
                ):
                    resolve_test_run.resolve("nyakang/nyaterm", SOURCE_SHA, "123")

    def test_explicit_run_requires_all_six_successful_jobs(self) -> None:
        missing = EXPECTED_NAMES[0]
        responses = iter((successful_run(), successful_jobs(omit=missing)))
        with mock.patch.object(resolve_test_run, "gh_api", side_effect=lambda _: next(responses)), self.assertRaisesRegex(
            ValueError, "six"
        ):
            resolve_test_run.resolve("nyakang/nyaterm", SOURCE_SHA, "123")

    def test_additional_rust_workflow_jobs_do_not_invalidate_full_test_evidence(self) -> None:
        payload = successful_jobs()
        payload["jobs"].extend(
            [
                {"name": "orchestrate", "conclusion": "success"},
                {"name": "Lint", "conclusion": "success"},
                {"name": "gate", "conclusion": "success"},
            ]
        )
        responses = iter((successful_run(), payload))
        with mock.patch.object(resolve_test_run, "gh_api", side_effect=lambda _: next(responses)):
            result = resolve_test_run.resolve("nyakang/nyaterm", SOURCE_SHA, "123")
        self.assertEqual(result["tests_reused"], "true")

    def test_fast_tier_run_is_rejected(self) -> None:
        fast_jobs = {"jobs": [{"name": name, "conclusion": "success"} for name in EXPECTED_NAMES[:4]]}
        responses = iter((successful_run(), fast_jobs))
        with mock.patch.object(resolve_test_run, "gh_api", side_effect=lambda _: next(responses)), self.assertRaises(
            ValueError
        ):
            resolve_test_run.resolve("nyakang/nyaterm", SOURCE_SHA, "123")

    def test_auto_discovery_selects_newest_valid_candidate(self) -> None:
        older = successful_run(101, created_at="2026-12-27T00:00:00Z")
        newest = successful_run(202, created_at="2026-12-28T00:00:00Z")
        responses = {
            "repos/nyakang/nyaterm/actions/workflows/rust.yml/runs?head_sha=" + SOURCE_SHA + "&status=completed&per_page=100": {
                "workflow_runs": [older, newest]
            },
            "repos/nyakang/nyaterm/actions/runs/101/jobs?filter=latest&per_page=100": successful_jobs(),
            "repos/nyakang/nyaterm/actions/runs/202/jobs?filter=latest&per_page=100": successful_jobs(),
        }
        with mock.patch.object(resolve_test_run, "gh_api", side_effect=responses.__getitem__) as api:
            result = resolve_test_run.resolve("nyakang/nyaterm", SOURCE_SHA)
        self.assertEqual(result["tested_run_id"], "202")
        self.assertEqual(result["tested_run_source"], "auto")

    def test_auto_discovery_skips_invalid_candidates_and_falls_back(self) -> None:
        candidate = successful_run(303, path=".github/workflows/other.yml")
        query = "repos/nyakang/nyaterm/actions/workflows/rust.yml/runs?head_sha=" + SOURCE_SHA + "&status=completed&per_page=100"
        with mock.patch.object(resolve_test_run, "gh_api", return_value={"workflow_runs": [candidate]}) as api:
            result = resolve_test_run.resolve("nyakang/nyaterm", SOURCE_SHA)
        self.assertEqual(result, {"tested_run_id": "", "tests_reused": "false", "tested_run_source": "fallback"})
        api.assert_called_once_with(query)


if __name__ == "__main__":
    unittest.main()
