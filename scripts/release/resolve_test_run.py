"""Resolve a successful full Rust CI run for an exact release source SHA."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import subprocess


EXPECTED_WORKFLOW = ".github/workflows/rust.yml"
EXPECTED_JOBS = frozenset(
    {
        "test / Test (linux-x64)",
        "test / Test (linux-desktop)",
        "test / Test (macos-arm64)",
        "test / Test (macos-desktop)",
        "test / Test (windows-x64)",
        "test / Test (windows-desktop)",
    }
)


def gh_api(path: str) -> object:
    try:
        output = subprocess.check_output(["gh", "api", path], text=True)
    except (OSError, subprocess.CalledProcessError) as error:
        raise RuntimeError(f"could not query GitHub Actions: {path}") from error
    return json.loads(output)


def validate_run_metadata(run: dict, source_sha: str) -> None:
    if run.get("path") != EXPECTED_WORKFLOW:
        raise ValueError("tested run was not produced by .github/workflows/rust.yml")
    if run.get("status") != "completed" or run.get("conclusion") != "success":
        raise ValueError("tested run did not complete successfully")
    if run.get("head_sha") != source_sha:
        raise ValueError("tested run SHA does not match the release source SHA")


def validate_run(run: dict, jobs: list[dict], source_sha: str) -> None:
    validate_run_metadata(run, source_sha)
    actual = {job.get("name"): job.get("conclusion") for job in jobs}
    if any(actual.get(name) != "success" for name in EXPECTED_JOBS):
        raise ValueError("tested run does not contain all six successful full-tier Rust test jobs")


def resolve(repository: str, source_sha: str, run_id: str = "") -> dict[str, str]:
    if not re.fullmatch(r"[0-9a-f]{40}", source_sha):
        raise ValueError("source SHA must be a full commit SHA")
    if run_id:
        if not re.fullmatch(r"[1-9][0-9]*", run_id):
            raise ValueError("tested_run_id must be a positive integer")
        run = gh_api(f"repos/{repository}/actions/runs/{run_id}")
        validate_run_metadata(run, source_sha)
        jobs = gh_api(f"repos/{repository}/actions/runs/{run_id}/jobs?filter=latest&per_page=100")
        validate_run(run, jobs["jobs"], source_sha)
        return {"tested_run_id": run_id, "tests_reused": "true", "tested_run_source": "explicit"}

    runs = gh_api(
        f"repos/{repository}/actions/workflows/rust.yml/runs?head_sha={source_sha}&status=completed&per_page=100"
    )
    candidates = [
        run for run in runs.get("workflow_runs", [])
        if run.get("conclusion") == "success" and run.get("head_sha") == source_sha
    ]
    candidates.sort(
        key=lambda run: (run.get("created_at", ""), int(run.get("id", 0))),
        reverse=True,
    )
    for run in candidates:
        try:
            validate_run_metadata(run, source_sha)
        except ValueError:
            continue
        jobs = gh_api(f"repos/{repository}/actions/runs/{run['id']}/jobs?filter=latest&per_page=100")
        try:
            validate_run(run, jobs["jobs"], source_sha)
        except ValueError:
            continue
        return {
            "tested_run_id": str(run["id"]),
            "tests_reused": "true",
            "tested_run_source": "auto",
        }
    return {"tested_run_id": "", "tests_reused": "false", "tested_run_source": "fallback"}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--repository", default=os.environ.get("GITHUB_REPOSITORY", ""))
    parser.add_argument("--source-sha", required=True)
    parser.add_argument("--run-id", default="")
    args = parser.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", args.repository):
        raise SystemExit("repository must be owner/name")
    result = resolve(args.repository, args.source_sha, args.run_id)
    output = Path(os.environ.get("GITHUB_OUTPUT", "/dev/stdout"))
    with output.open("a", encoding="utf-8") as stream:
        for key, value in result.items():
            stream.write(f"{key}={value}\n")
    print(f"Rust test reuse: {result['tests_reused']} ({result['tested_run_source']})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
