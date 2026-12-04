"""Reject failed or tampered tool downloads before privileged installation."""

from __future__ import annotations

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


INSTALLER = Path(__file__).resolve().parents[1] / "ci/install-minisign.sh"


@unittest.skipUnless(os.name == "posix" and shutil.which("bash") and shutil.which("sha256sum"),
                     "requires Bash and sha256sum")
class MinisignInstallerTests(unittest.TestCase):
    def test_failed_download_never_attempts_privileged_installation(self) -> None:
        self.assert_rejected("exit 22\n")

    def test_tampered_archive_is_rejected_before_extraction_or_installation(self) -> None:
        result = self.assert_rejected(
            'while [[ "$1" != "--output" ]]; do shift; done\n'
            'printf "tampered download" > "$2"\n'
        )
        self.assertIn("FAILED", result.stdout)

    def test_unsupported_architecture_is_rejected_before_download(self) -> None:
        result = self.assert_rejected("exit 99\n", architecture="riscv64")
        self.assertIn("Unsupported Linux architecture", result.stderr)

    def assert_rejected(self, download: str, *, architecture: str = "x86_64") -> subprocess.CompletedProcess:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            marker = root / "unsafe-operation"
            scratch = root / "scratch"
            scratch.mkdir()
            scripts = {
                "uname": f"echo {architecture}\n",
                "curl": download,
                "sudo": 'touch "$INSTALL_MARKER"\nexit 99\n',
                "tar": 'touch "$INSTALL_MARKER"\nexit 99\n',
            }
            for name, body in scripts.items():
                path = root / name
                path.write_text("#!/usr/bin/env bash\nset -eu\n" + body)
                path.chmod(0o755)
            env = dict(os.environ, PATH=f"{root}:{os.environ['PATH']}",
                       INSTALL_MARKER=str(marker), TMPDIR=str(scratch))
            result = subprocess.run(["bash", str(INSTALLER)], env=env,
                                    capture_output=True, text=True, timeout=10)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(marker.exists())
            self.assertEqual(list(scratch.iterdir()), [])
            return result


if __name__ == "__main__":
    unittest.main()
