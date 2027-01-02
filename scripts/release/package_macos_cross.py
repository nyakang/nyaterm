#!/usr/bin/env python3
"""Stage and validate experimental Linux-built macOS packages without publishing."""

from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import shutil

import package_native
import verify_native_package


TARGETS = ("aarch64-apple-darwin", "x86_64-apple-darwin")


def stage(target: str) -> dict[str, str]:
    info = package_native.target_info(target)
    version = package_native.workspace_version()
    identity = package_native.release_identity(version)
    package_native.reset_output()
    binary = package_native.build_application(target)
    bundle = package_native.create_macos_bundle(binary, info, version)
    return {
        "bundle": str(bundle),
        "app-name": identity.display_name,
        "bundle-id": identity.macos_identifier,
        "version": version,
    }


def collect(target: str, archive: Path, dmg: Path) -> None:
    info = package_native.target_info(target)
    version = package_native.workspace_version()
    # Validate the actual signed archive returned by the third-party packager.
    verify_native_package.verify_macos_archive(archive, target, version)
    prefix = f"NyaTerm_{version}_{info.label}"
    outputs = ((archive, f"{prefix}.app.tar.gz"), (dmg, f"{prefix}.dmg"))
    package_native.DIST_DIR.mkdir(parents=True, exist_ok=True)
    checksums = []
    for source, name in outputs:
        destination = package_native.DIST_DIR / name
        shutil.copy2(source, destination)
        with destination.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        checksums.append(f"{digest}  {name}\n")
    (package_native.DIST_DIR / "SHA256SUMS").write_text("".join(checksums), encoding="utf-8")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    build = commands.add_parser("stage", help="Build the app and MCP, then stage the standard bundle")
    build.add_argument("--target", choices=TARGETS, required=True)
    verify = commands.add_parser("collect", help="Validate and name the signed packaging outputs")
    verify.add_argument("--target", choices=TARGETS, required=True)
    verify.add_argument("--archive", type=Path, required=True)
    verify.add_argument("--dmg", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "stage":
        outputs = stage(args.target)
        if output := os.environ.get("GITHUB_OUTPUT"):
            with open(output, "a", encoding="utf-8") as stream:
                for key, value in outputs.items():
                    stream.write(f"{key}={value}\n")
        else:
            for key, value in outputs.items():
                print(f"{key}={value}")
    else:
        collect(args.target, args.archive, args.dmg)


if __name__ == "__main__":
    main()
