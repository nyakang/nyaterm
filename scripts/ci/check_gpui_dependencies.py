#!/usr/bin/env python3
"""Verify that the application and Kit resolve one published GPUI fork family."""
from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
import tomllib
from urllib.parse import parse_qs, urlsplit

ROOT = Path(__file__).resolve().parents[2]
KIT_PACKAGES = {
    "gpui-base", "gpui-component", "gpui-component-macros", "gpui-kit", "gpui-kit-assets"
}


def active_metadata(metadata: dict, tree: str) -> dict:
    # Metadata over-approximates weak optional features across target platforms.
    # Cargo tree applies feature selection; metadata supplies full Git identities.
    # Keep every source for a selected name/version so duplicates cannot hide.
    active = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    return {"packages": [package for package in metadata["packages"]
                         if (package["name"], "v" + package["version"]) in active]}


def problems(metadata: dict, gpui_revision: str, kit_revision: str) -> list[str]:
    errors = []
    resolved_revisions: dict[str, set[str]] = {}
    packages = metadata["packages"]
    for name in ("gpui", "gpui_platform", "gpui-base", "gpui-kit"):
        count = sum(package["name"] == name for package in packages)
        if count != 1:
            errors.append(f"expected one {name} package, found {count}")
    for package in packages:
        name = package["name"]
        if not (name == "gpui" or name.startswith(("gpui_", "gpui-"))):
            continue
        repository = "gpui-kit" if name in KIT_PACKAGES else "gpui"
        revision = kit_revision if name in KIT_PACKAGES else gpui_revision
        source = package.get("source") or ""
        parsed = urlsplit(source.removeprefix("git+"))
        if (
            not source.startswith("git+")
            or f"{parsed.scheme}://{parsed.netloc}{parsed.path}" != f"https://github.com/nyakang/{repository}"
            or parse_qs(parsed.query).get("rev") != [revision]
            or len(parsed.fragment) != 40
            or any(character not in "0123456789abcdef" for character in parsed.fragment)
            or not parsed.fragment.startswith(revision)
        ):
            errors.append(f"{name} must resolve to nyakang/{repository}@{revision}; found {source or 'path dependency'}")
        else:
            # Cargo expands an abbreviated manifest revision to a full commit.
            # All members of each fork family must still resolve to one commit.
            resolved_revisions.setdefault(repository, set()).add(parsed.fragment)
    for repository, revisions in resolved_revisions.items():
        if len(revisions) != 1:
            errors.append(f"nyakang/{repository} resolves to multiple commits: {', '.join(sorted(revisions))}")
    return errors


def main() -> int:
    manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
    deps = manifest["workspace"]["dependencies"]
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--format-version", "1"], cwd=ROOT
    ))
    tree = subprocess.check_output(
        ["cargo", "tree", "--workspace", "--target", "all", "--edges", "normal,build,dev",
         "--prefix", "none", "--format", "{p}", "--locked"], cwd=ROOT, text=True
    )
    errors = problems(active_metadata(metadata, tree), deps["gpui"]["rev"], deps["gpui-kit"]["rev"])
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print("Application and Kit share one published GPUI fork revision.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
