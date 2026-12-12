"""Select release recovery artifacts and strictly verify raw archive downloads.

This standalone helper is loaded from the triggering workflow revision into
RUNNER_TEMP. Never copy it into the frozen source tree: provenance hashes that
tree's release scripts and workflows as part of the original build identity.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tempfile
import zipfile


PLATFORMS = (
    "macos-x64", "macos-arm64", "windows-x64", "windows-arm64",
    "linux-x64", "linux-arm64", "linux-x64-glibc231", "linux-arm64-glibc231",
)
TEST_JOBS = {
    f"test / Test ({label})" for label in (
        "linux-x64", "linux-desktop", "macos-arm64", "macos-desktop",
        "windows-x64", "windows-desktop",
    )
}
RAW_ARTIFACTS = {f"{prefix}-{platform}" for prefix in ("NyaTerm", "provenance")
                 for platform in PLATFORMS}


def repair_focal_gate(path: Path) -> None:
    # Only the original v2.1.1 packager needs this backport. The builder and
    # verifier apply the same change before computing the build config digest.
    original = path.read_bytes()
    if hashlib.sha256(original).hexdigest() == "b7bc38051efa672fc9be01faa32a677d64ab7440c869c29fe8c8fb667233f283":
        path.write_bytes(original.replace(
            b'    "libgdk_pixbuf-2.0.so.0",',
            b"    # Focal's libgtk-3-0 requires these; arm64 also links them directly.\n"
            b'    "libcairo-gobject.so.2", "libcairo.so.2", "libpango-1.0.so.0",\n'
            b'    "libgdk_pixbuf-2.0.so.0",', 1))


def api(path: str):
    return json.loads(subprocess.check_output(["gh", "api", path], text=True))


def pages(path: str, key: str) -> list[dict]:
    result = []
    separator = "&" if "?" in path else "?"
    page = 1
    while True:
        batch = api(f"{path}{separator}per_page=100&page={page}")[key]
        result.extend(batch)
        if len(batch) < 100:
            return result
        page += 1


def missing_platforms(artifacts: list[dict]) -> list[str]:
    names = {item["name"] for item in artifacts}
    return [label for label in PLATFORMS if f"NyaTerm-{label}" not in names]


def matrices(missing: list[str]) -> dict[str, list[str]]:
    return {"native": [p for p in missing if not p.endswith("-glibc231")],
            "focal": [p.split("-")[1] for p in missing if p.endswith("-glibc231")]}


def select(run: dict, workflow_id: int, artifacts: list[dict], jobs: list[dict],
           *, repair_sha: str = "") -> tuple[str, list[dict]]:
    if run["workflow_id"] != workflow_id:
        raise ValueError("source run was not produced by release.yml")
    if run["status"] != "completed":
        raise ValueError("source run has not completed")
    candidates = [item for item in artifacts if item["name"] == "release-candidate"]
    if candidates:
        # Do not silently downgrade an expired or ambiguous signed candidate.
        if len(candidates) != 1 or candidates[0]["expired"]:
            raise ValueError("signed candidate is expired or ambiguous")
        return "signed", candidates

    preflight = [job for job in jobs if job["name"] == "Preflight"]
    if len(preflight) != 1 or preflight[0]["conclusion"] != "success":
        raise ValueError("raw recovery requires successful source Preflight checks")
    tests = [job for job in jobs if job["name"].startswith("test /")]
    if ({job["name"] for job in tests} != TEST_JOBS or len(tests) != len(TEST_JOBS)
            or any(job["conclusion"] != "success" for job in tests)):
        raise ValueError("raw recovery requires all six source Rust test jobs to succeed")
    selected = [item for item in artifacts
                if item["name"].startswith(("NyaTerm-", "provenance-"))]
    missing = missing_platforms(selected)
    if repair_sha and missing:
        if run["head_sha"] != repair_sha or run.get("event") != "push":
            raise ValueError("partial recovery requires the original tag push SHA")
        if not selected:
            raise ValueError("no packages available for partial recovery")
        # Never discard partial uploads, expired packages or duplicate records.
        absent = {f"{prefix}-{label}" for label in missing for prefix in ("NyaTerm", "provenance")}
        validate_archives(run, selected, RAW_ARTIFACTS - absent)
        return "repair", selected
    validate_archives(run, selected, RAW_ARTIFACTS)
    return "raw", selected


def validate_archives(run: dict, selected: list[dict], expected: set[str]) -> None:
    if {item["name"] for item in selected} != expected or len(selected) != len(expected):
        raise ValueError("raw package/provenance artifact inventory is incomplete or ambiguous")
    for item in selected:
        if item["expired"] or item["size_in_bytes"] <= 0:
            raise ValueError(f"artifact is expired or empty: {item['name']}")
        if not re.fullmatch(r"sha256:[0-9a-f]{64}", item.get("digest") or ""):
            raise ValueError(f"artifact has no valid SHA256 digest: {item['name']}")
        origin = item.get("workflow_run") or {}
        if origin.get("id") != run["id"] or origin.get("head_sha") != run["head_sha"]:
            raise ValueError(f"artifact belongs to another source run: {item['name']}")


def resolve(repository: str, run_id: str, *, repair_sha: str = "") -> tuple[str, list[dict]]:
    if not re.fullmatch(r"[1-9][0-9]*", run_id):
        raise ValueError("source_run_id must be a positive numeric run ID")
    base = f"repos/{repository}/actions"
    run = api(f"{base}/runs/{run_id}")
    workflow = api(f"{base}/workflows/release.yml")
    artifacts = pages(f"{base}/runs/{run_id}/artifacts", "artifacts")
    # The latest view includes successful jobs retained by a partial re-run.
    jobs = [] if any(item["name"] == "release-candidate" for item in artifacts) else pages(
        f"{base}/runs/{run_id}/jobs?filter=latest", "jobs")
    return select(run, workflow["id"], artifacts, jobs, repair_sha=repair_sha)


def extract_verified(archive: Path, digest: str, destination: Path) -> None:
    with archive.open("rb") as stream:
        actual = "sha256:" + hashlib.file_digest(stream, "sha256").hexdigest()
    if actual != digest:
        raise ValueError("downloaded artifact SHA256 mismatch")
    with zipfile.ZipFile(archive) as zipped:
        members = zipped.infolist()
        names = [member.filename for member in members]
        if len(names) != len(set(names)):
            raise ValueError("duplicate artifact archive entry")
        # Package upload steps produce flat inventories. Reject directories,
        # symlinks and collisions instead of merging arbitrary ZIP paths.
        for member in members:
            name = member.filename
            mode = member.external_attr >> 16
            if (not name or name in (".", "..") or "/" in name or "\\" in name
                    or ":" in name or stat.S_ISLNK(mode) or member.is_dir()
                    or (destination / name).exists()):
                raise ValueError(f"unsafe or duplicate artifact archive entry: {name}")
        destination.mkdir(parents=True, exist_ok=True)
        for member in members:
            with zipped.open(member) as source, (destination / member.filename).open("xb") as target:
                shutil.copyfileobj(source, target)


def download(repository: str, artifacts: list[dict], directory: Path) -> None:
    for item in artifacts:
        target = directory / ("provenance" if item["name"].startswith("provenance-") else "dist-release")
        with tempfile.TemporaryDirectory(prefix="nyaterm-recovery-") as folder:
            archive = Path(folder) / "artifact.zip"
            with archive.open("wb") as stream:
                subprocess.run(["gh", "api", f"repos/{repository}/actions/artifacts/{item['id']}/zip"],
                               stdout=stream, check=True)
            extract_verified(archive, item["digest"], target)
        print(f"Verified and extracted {item['name']}", flush=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("resolve", "download"))
    parser.add_argument("--repository", required=True)
    parser.add_argument("--run-id", required=True)
    parser.add_argument("--directory", type=Path, default=Path.cwd())
    args = parser.parse_args()
    mode, artifacts = resolve(args.repository, args.run_id, repair_sha=os.environ.get("REPAIR_SHA", ""))
    if args.operation == "resolve":
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as stream:
            stream.write(f"recovery_mode={mode}\n")
            if mode == "repair":
                missing = missing_platforms(artifacts)
                stream.write(f"missing={json.dumps(missing)}\n")
                for group, labels in matrices(missing).items():
                    if labels:
                        stream.write(f"{group}={json.dumps(labels)}\n")
                print("Rebuild only: " + ", ".join(missing))
        print(f"Source run {args.run_id}: {mode} recovery ({len(artifacts)} artifacts)")
    else:
        if mode == "repair":
            missing = missing_platforms(artifacts)
            if missing != json.loads(os.environ["MISSING"]):
                raise ValueError("source inventory changed after preflight")
            current = {"id": int(os.environ["GITHUB_RUN_ID"]), "head_sha": os.environ["GITHUB_SHA"]}
            path = f"repos/{args.repository}/actions/runs/{current['id']}/artifacts"
            rebuilt = [item for item in pages(path, "artifacts")
                       if item["name"].startswith(("NyaTerm-", "provenance-"))]
            validate_archives(current, rebuilt, RAW_ARTIFACTS - {item["name"] for item in artifacts})
            artifacts.extend(rebuilt)
            (args.directory / "repair.json").write_text(json.dumps({
                "source_run_id": args.run_id, "repair_run_id": str(current["id"]), "rebuilt": missing,
            }) + "\n", encoding="utf-8")
        elif mode != "raw" or os.environ.get("MISSING"):
            raise ValueError("source artifacts changed after preflight")
        download(args.repository, artifacts, args.directory)


if __name__ == "__main__":
    main()
