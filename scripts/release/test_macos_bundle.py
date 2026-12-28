"""Smoke-test an x86_64 macOS bundle through Rosetta on Apple Silicon."""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import platform
import subprocess
import tarfile
import tempfile
import time


def extract_bundle(archive: Path, destination: Path) -> Path:
    with tarfile.open(archive, "r:gz") as bundle:
        bundle.extractall(destination, filter="data")
    apps = list(destination.glob("*.app"))
    if len(apps) != 1:
        raise RuntimeError("macOS archive must contain exactly one app bundle")
    return apps[0]


def smoke_test(archive: Path) -> None:
    if platform.system() != "Darwin" or platform.machine() != "arm64":
        raise RuntimeError("Rosetta smoke test must run on an Apple Silicon macOS runner")
    subprocess.run(["arch", "-x86_64", "/usr/bin/true"], check=True)
    with tempfile.TemporaryDirectory(prefix="nyaterm-rosetta-") as directory:
        root = Path(directory)
        app = extract_bundle(archive, root / "bundle")
        binary = app / "Contents" / "MacOS" / "NyaTerm"
        if not binary.is_file():
            raise RuntimeError(f"missing application binary: {binary}")
        file_output = subprocess.check_output(["file", "-b", str(binary)], text=True)
        if "x86_64" not in file_output:
            raise RuntimeError(f"application is not x86_64: {file_output.strip()}")
        environment = os.environ.copy()
        environment.update({"HOME": str(root / "home"), "TMPDIR": str(root / "tmp")})
        (root / "home").mkdir()
        (root / "tmp").mkdir()
        process = subprocess.Popen(
            ["arch", "-x86_64", str(binary)],
            env=environment,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
        try:
            time.sleep(4)
            if process.poll() is not None:
                raise RuntimeError(f"Rosetta process exited before smoke-test readiness: {process.returncode}")
        finally:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    smoke_test(args.archive)
    print("Rosetta x86_64 macOS bundle smoke test passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
