"""Check cross-packaging against NyaTerm's actual bundle/archive contracts."""

from __future__ import annotations

import hashlib
from pathlib import Path
import plistlib
import struct
import sys
import tarfile
import tempfile
import unittest
from unittest import mock


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "release"))
import package_macos_cross
import package_native


class MacosCrossPackageTests(unittest.TestCase):
    def test_both_architectures_preserve_stable_and_preview_bundle_contracts(self):
        for target, cpu in (("aarch64-apple-darwin", 0x0100000C),
                            ("x86_64-apple-darwin", 0x01000007)):
            for version in ("2.1.1", "2.1.1-preview.1"):
                with self.subTest(target=target, version=version), tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    binary = root / "nyaterm"
                    helper = root / "nyaterm-mcp"
                    macho = struct.pack("<8I", 0xFEEDFACF, cpu, 0, 2, 0, 0, 0, 0)
                    binary.write_bytes(macho)
                    helper.write_bytes(macho)
                    with (mock.patch.object(package_native, "WORK_DIR", root / "work"),
                          mock.patch.object(package_native, "DIST_DIR", root / "dist"),
                          mock.patch.object(package_native, "workspace_version", return_value=version),
                          mock.patch.object(package_native, "build_application", return_value=binary),
                          mock.patch.object(package_native, "helper_binary_paths", return_value=[helper]),
                          mock.patch.object(package_native, "run") as native_tools):
                        outputs = package_macos_cross.stage(target)
                        native_tools.assert_not_called()
                        bundle = Path(outputs["bundle"])
                        identity = package_native.release_identity(version)
                        self.assertEqual(bundle.name, identity.macos_bundle_name)
                        plist = plistlib.loads((bundle / "Contents/Info.plist").read_bytes())
                        self.assertEqual(plist["LSMinimumSystemVersion"], "12.0")
                        for name in ("NyaTerm", "nyaterm-mcp"):
                            self.assertTrue((bundle / "Contents/MacOS" / name).stat().st_mode & 0o111)
                        archive = root / "packaged.tar.gz"
                        with tarfile.open(archive, "w:gz") as stream:
                            stream.add(bundle, arcname=bundle.name)
                        dmg = root / "packaged.dmg"
                        dmg.write_bytes(b"DMG verification is performed by the packaging action")
                        package_macos_cross.collect(target, archive, dmg)
                        label = package_native.target_info(target).label
                        prefix = f"NyaTerm_{version}_{label}"
                        dist = root / "dist"
                        self.assertEqual({path.name for path in dist.iterdir()},
                                         {f"{prefix}.dmg", f"{prefix}.app.tar.gz", "SHA256SUMS"})
                        for line in (dist / "SHA256SUMS").read_text().splitlines():
                            digest, filename = line.split("  ")
                            self.assertEqual(hashlib.sha256((dist / filename).read_bytes()).hexdigest(), digest)
                        # A bad archive must fail before overwriting collected packages.
                        helper.unlink()
                        (bundle / "Contents/MacOS/nyaterm-mcp").unlink()
                        with tarfile.open(archive, "w:gz") as stream:
                            stream.add(bundle, arcname=bundle.name)
                        original = (dist / f"{prefix}.app.tar.gz").read_bytes()
                        with self.assertRaisesRegex(RuntimeError, "missing.*nyaterm-mcp"):
                            package_macos_cross.collect(target, archive, dmg)
                        self.assertEqual((dist / f"{prefix}.app.tar.gz").read_bytes(), original)


if __name__ == "__main__":
    unittest.main()
