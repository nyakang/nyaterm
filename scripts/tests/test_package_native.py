from __future__ import annotations

import io
import plistlib
import os
import platform
import shutil
import subprocess
import struct
import tarfile
import tomllib
from contextlib import contextmanager
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock


RELEASE_SCRIPTS = Path(__file__).resolve().parents[1] / "release"
sys.path.insert(0, str(RELEASE_SCRIPTS))

import package_native  # noqa: E402
import verify_native_package  # noqa: E402


@contextmanager
def staged_package(target: str):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        binary = root / "build" / "nyaterm"
        binary.parent.mkdir()
        binary.write_bytes(b"application")
        suffix = ".exe" if "windows" in target else ""
        helpers = [binary.parent / f"{name}{suffix}" for name in package_native.helper_bins(target)]
        for helper in helpers:
            helper.write_bytes(b"helper")
        if "windows" in target:
            for relative in package_native.conpty_files(target):
                path = root / "staging/resources/windows/conpty" / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"MZ")

        def run(command, **kwargs):
            if command[0] == "rpmbuild":
                output = root / "work" / "rpm" / "rpmbuild" / "RPMS" / package_native.linux_rpm_arch(target)
                output.mkdir(parents=True)
                (output / "test.rpm").write_bytes(b"rpm")

        with (
            mock.patch.object(package_native, "WORK_DIR", root / "work"),
            mock.patch.object(package_native, "DIST_DIR", root / "dist"),
            mock.patch.object(package_native.prepare_conpty, "STAGING", root / "staging"),
            mock.patch.object(package_native, "helper_binary_paths", return_value=helpers),
            mock.patch.object(package_native, "require_tool", side_effect=lambda name: name),
            mock.patch.object(package_native, "find_makensis", return_value="makensis"),
            mock.patch.object(package_native.windows_msi, "find_wix", return_value="wix"),
            mock.patch.object(package_native, "run", side_effect=run),
            mock.patch.object(package_native, "linux_deb_dependencies", return_value="libc6"),
            mock.patch.object(package_native.linux_appimage, "bundle_openssl"),
        ):
            package_native.WORK_DIR.mkdir()
            package_native.DIST_DIR.mkdir()
            yield root, binary, package_native.target_info(target)


class PackageNativeTests(unittest.TestCase):
    def test_mime_registration_requires_the_connection_type_and_extension(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            package_native.spice_associations.write_linux_mime(root, "nyaterm")
            data = (root / "usr/share/mime/packages/nyaterm-spice.xml").read_bytes()
            package_native.spice_associations.verify_linux_mime(data)
            for broken in (data.replace(b"*.vv", b"*.txt"),
                           data.replace(b"application/x-virt-viewer", b"text/plain")):
                with self.assertRaises(RuntimeError):
                    package_native.spice_associations.verify_linux_mime(broken)

    @unittest.skipUnless(os.name == "posix" and platform.machine() == "x86_64" and all(shutil.which(tool) for tool in
                         ("rpmbuild", "rpm2cpio", "cc")), "native RPM and C tools required")
    def test_real_rpm_preserves_application_bytes_and_excludes_native_components(self):
        target = "x86_64-unknown-linux-gnu"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "probe.c"
            source.write_text("int main(void) { return 0; }\n")
            binary = root / "nyaterm"
            subprocess.run(["cc", "-g", str(source), "-o", str(binary)], check=True)
            original = binary.read_bytes()
            helpers = []
            for name in package_native.helper_bins(target):
                helper = root / name
                shutil.copy2(binary, helper)
                helpers.append(helper)
            dist = root / "dist"
            dist.mkdir()
            with mock.patch.object(package_native, "WORK_DIR", root / "work"), \
                    mock.patch.object(package_native, "DIST_DIR", dist), \
                    mock.patch.object(package_native, "helper_binary_paths", return_value=helpers):
                package_native.create_linux_rpm(binary, package_native.target_info(target), "2.0.0", "2.0.0")
            artifact = next(dist.glob("*.rpm"))
            payload = verify_native_package.read_rpm_payload(artifact)
            self.assertEqual(payload["opt/nyaterm/nyaterm"], original)
            self.assertEqual(payload["opt/nyaterm/nyaterm-mcp"], original)
            for component in ("rdp", "vnc", "spice", "android"):
                self.assertNotIn(f"opt/nyaterm/nyaterm-{component}-helper", payload)
            self.assertFalse(any(name.startswith(("opt/nyaterm/adb/", "opt/nyaterm/android-libs/",
                                                  "opt/nyaterm/spice/")) for name in payload))

    def test_rpm_keeps_hashed_binaries_and_other_postprocessing(self):
        target = "x86_64-unknown-linux-gnu"
        with staged_package(target) as (_, binary, info):
            package_native.create_linux_rpm(binary, info, "2.0.0", "2.0.0")
            commands = [call.args[0] for call in package_native.run.call_args_list]
            rpm = next(command for command in commands if command[0] == "rpmbuild")
            self.assertIn("__strip /bin/true", rpm)
            self.assertNotIn("__os_install_post %{nil}", rpm)

    @unittest.skipUnless(shutil.which("dpkg-deb"), "dpkg-deb is not installed")
    def test_real_deb_icons_are_readable_root_owned_and_repaired_on_configure(self) -> None:
        for version in ("2.0.0", "2.0.0-preview.1"):
            with self.subTest(version=version), staged_package("x86_64-unknown-linux-gnu") as (root, binary, info):
                icon_source = root / "icons"
                shutil.copytree(package_native.ICON_DIR, icon_source)
                for source in icon_source.glob("*.png"):
                    source.chmod(0o600)
                with (
                    mock.patch.object(package_native, "ICON_DIR", icon_source),
                    mock.patch.object(package_native, "run", side_effect=lambda command: subprocess.run(
                        command, check=True, stdout=subprocess.DEVNULL)),
                ):
                    package_native.create_linux_deb(binary, info, version, version)
                identity = package_native.release_identity(version)
                deb = next((root / "dist").glob("*.deb"))
                verify_native_package.verify_deb(deb, info.target, version)
                data = subprocess.check_output(["dpkg-deb", "--fsys-tarfile", str(deb)])
                with tarfile.open(fileobj=io.BytesIO(data)) as archive:
                    self.assertTrue(all(member.uid == member.gid == 0 for member in archive))
                postinst = root / "work/deb/DEBIAN/postinst"
                self.assertEqual(postinst.stat().st_mode & 0o777, 0o755)
                subprocess.run(["sh", "-n", str(postinst)], check=True)
                hicolor = root / "work/deb/usr/share/icons/hicolor"
                script = root / "postinst-test"
                # Exercise the real maintainer script against the staged tree.
                # MIME/desktop cache tools must not update the runner's host data.
                staged_share = root / "work/deb/usr/share"
                script.write_text(postinst.read_text().replace("/usr/share/", f"{staged_share}/"))
                icon = hicolor / "128x128/apps" / f"{identity.desktop_id}.png"
                unrelated = icon.with_name("unrelated.png")
                unrelated.write_bytes(b"unrelated")
                unrelated.chmod(0o600)
                # A removed optional size must not break upgrade/reconfigure.
                (hicolor / "32x32/apps" / f"{identity.desktop_id}.png").unlink()
                icon.chmod(0o600)
                subprocess.run(["sh", str(script), "abort-upgrade"], check=True)
                self.assertEqual(icon.stat().st_mode & 0o777, 0o600)
                for _ in range(2):
                    subprocess.run(["sh", str(script), "configure"], check=True)
                    self.assertEqual(icon.stat().st_mode & 0o777, 0o644)
                    self.assertEqual(unrelated.stat().st_mode & 0o777, 0o600)
                icon.unlink()
                icon.symlink_to(unrelated)
                subprocess.run(["sh", str(script), "configure"], check=True)
                self.assertEqual(unrelated.stat().st_mode & 0o777, 0o600)

    def test_release_uses_compressed_catalog_and_configurable_desktop_codegen(self) -> None:
        manifest = tomllib.loads((package_native.ROOT_DIR / "Cargo.toml").read_text(encoding="utf-8"))
        profiles = manifest["profile"]["release"]["package"]
        override = ("--config", "profile.release.package.nyaterm-desktop.codegen-units=1")
        for target in package_native.TARGETS:
            with (self.subTest(target=target),
                  mock.patch.object(package_native, "release_binary_path", return_value=Path(__file__)),
                  mock.patch.object(package_native, "run") as run,
                  mock.patch.dict(package_native.os.environ, {}, clear=False)):
                package_native.build_application(target)
                command = run.call_args.args[0]
                self.assertNotIn(override[0], command)

        with (mock.patch.object(package_native, "release_binary_path", return_value=Path(__file__)),
              mock.patch.object(package_native, "run") as run,
              mock.patch.dict(package_native.os.environ, {"NYATERM_DESKTOP_CODEGEN_UNITS": "1"}, clear=False)):
            package_native.build_application("x86_64-pc-windows-msvc")
            command = run.call_args.args[0]
            self.assertIn(override, list(zip(command, command[1:])))

    def test_windows_release_builds_use_one_static_crt_and_preserve_existing_flags(self) -> None:
        for target in ("x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc", "x86_64-unknown-linux-gnu"):
            for existing in ({"RUSTFLAGS": "-C debuginfo=1"}, {"CARGO_ENCODED_RUSTFLAGS": "-C\x1fdebuginfo=1"}):
                with self.subTest(target=target, existing=existing), tempfile.TemporaryDirectory() as directory:
                    binary = Path(directory) / "binary"
                    binary.write_bytes(b"fixture")
                    with (mock.patch.dict(package_native.os.environ, existing, clear=True),
                          mock.patch.object(package_native, "release_binary_path", return_value=binary),
                          mock.patch.object(package_native, "run") as run):
                        self.assertEqual(package_native.build_binary("nyaterm-app", "nyaterm", target), binary)
                    environment = run.call_args.kwargs["env"]
                    if target.endswith("-windows-msvc"):
                        self.assertEqual(environment["CARGO_ENCODED_RUSTFLAGS"],
                                         "-C\x1fdebuginfo=1\x1f-C\x1ftarget-feature=+crt-static")
                    else:
                        self.assertEqual(environment["NYATERM_COMPONENT_TARGET"], target)

    def test_application_build_compiles_app_and_helpers_in_one_cargo_invocation(self) -> None:
        target = "x86_64-apple-darwin"
        names = ("nyaterm", *package_native.helper_bins(target))
        binaries = {name: Path(tempfile.gettempdir()) / f"{name}-release-fixture" for name in names}
        for path in binaries.values():
            path.write_bytes(b"fixture")
        self.addCleanup(lambda: [path.unlink(missing_ok=True) for path in binaries.values()])
        with (
            mock.patch.dict(package_native.os.environ, {"NYATERM_CARGO_TIMINGS": "1"}, clear=False),
            mock.patch.object(package_native, "release_binary_path", side_effect=lambda _, name: binaries[name]),
            mock.patch.object(package_native, "run") as run,
        ):
            result = package_native.build_application(target)
        self.assertEqual(result, binaries["nyaterm"])
        self.assertEqual(run.call_count, 1)
        command = run.call_args.args[0]
        self.assertEqual(command[:6], ["cargo", "build", "--release", "--target", target, "--locked"])
        self.assertTrue(command[-1] == "--timings")
        for name in names:
            self.assertIn(("--bin", name), list(zip(command, command[1:])))
            self.assertIn("-p", command)

    def test_portable_packages_match_shared_contract_for_both_architectures(self) -> None:
        for target in ("x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"):
            with self.subTest(target=target), staged_package(target) as (root, binary, info):
                package_native.create_windows_packages(binary, info, "2.0.1", "2.0.1")
                path = root / f"dist/NyaTerm_2.0.1_{info.label}_portable.zip"
                with zipfile.ZipFile(path) as archive:
                    actual = {entry.filename for entry in archive.infolist()
                              if not entry.is_dir()}
                self.assertEqual(actual, package_native.windows_portable.archive_files(target))

    @unittest.skipUnless(shutil.which("makensis"), "NSIS is not installed")
    def test_windows_installer_with_conpty_compiles_with_nsis(self) -> None:
        with staged_package("x86_64-pc-windows-msvc") as (root, binary, info):
            with (
                mock.patch.object(package_native, "find_makensis", return_value=shutil.which("makensis")),
                mock.patch.object(package_native, "create_windows_msi"),
                mock.patch.object(
                    package_native,
                    "run",
                    side_effect=lambda command: subprocess.run(
                        command, check=True, capture_output=True, text=True
                    ),
                ),
            ):
                package_native.create_windows_packages(binary, info, "2.0.0", "2.0.0")
            self.assertGreater(
                (root / "dist/NyaTerm_2.0.0_windows_x64-setup.exe").stat().st_size,
                1024,
            )

    @unittest.skipUnless(sys.platform == "win32" and shutil.which("makensis"), "requires Windows NSIS")
    def test_windows_installer_normalizes_legacy_registry_directory_and_old_updater_override(self) -> None:
        import winreg

        with staged_package("x86_64-pc-windows-msvc") as (root, binary, info):
            package_native.create_windows_packages(binary, info, "2.0.0", "2.0.0")
            script = (root / "work" / "nyaterm-installer.nsi").read_text()
            init = script[script.index("Function .onInit"):].split("FunctionEnd", 1)[0]
            # Run only the generated initializer, without installing files or changing associations.
            key = rf"Software\NyaTermTest-{root.name}"
            probe = root / "probe.nsi"
            probe.write_text(
                rf'''
                Unicode true
                RequestExecutionLevel user
                OutFile "probe.exe"
                InstallDirRegKey HKCU "{key}" "InstallDir"
                {init}
                FunctionEnd
                Section
                  WriteRegStr HKCU "{key}" "InstallDir" "$INSTDIR"
                SectionEnd
                ''',
                encoding="utf-8",
            )
            subprocess.run(["makensis", str(probe)], cwd=root, check=True)
            directory = root / "NyaTerm Preview"
            directory.mkdir()
            legacy = "\\\\?\\" + str(directory)
            try:
                with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, key, access=winreg.KEY_READ | winreg.KEY_WRITE) as handle:
                    for saved, override in [(legacy, ""), (str(directory), ""), (str(root), f" /D={legacy}")]:
                        with self.subTest(saved=saved, override=override):
                            winreg.SetValueEx(handle, "InstallDir", 0, winreg.REG_SZ, saved)
                            subprocess.run(f'"{root / "probe.exe"}" /S{override}', check=True, timeout=30)
                            value, _ = winreg.QueryValueEx(handle, "InstallDir")
                            self.assertEqual(value.rstrip("\\"), str(directory))
            finally:
                winreg.DeleteKey(winreg.HKEY_CURRENT_USER, key)

    def test_semver_resolves_application_identity(self) -> None:
        for version in ("2.0.0", "2.0.1", "2.1.0", "2.0.0+build-with-hyphen"):
            self.assertEqual(package_native.release_identity(version), package_native.STABLE_IDENTITY)
        for version in ("2.0.0-preview.1", "2.0.0-preview.2", "2.0.0-beta.1", "2.0.0-rc.1"):
            self.assertEqual(package_native.release_identity(version), package_native.PREVIEW_IDENTITY)
        for version in ("02.0.0", "2.0.0-preview.01", "2.0.0-", "2.0.0+", "2.0.0-a..b"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                package_native.release_identity(version)

    def test_windows_identity_isolation_in_generated_installer(self) -> None:
        for version in ("2.0.0", "2.0.0-preview.1"):
            with self.subTest(version=version), staged_package("x86_64-pc-windows-msvc") as (root, binary, info):
                identity = package_native.release_identity(version)
                package_native.create_windows_packages(binary, info, version, version)
                script = (root / "work" / "nyaterm-installer.nsi").read_text()
                verify_native_package.verify_windows_installer_script(script, version)
                numeric_version = package_native.windows_numeric_version(version)
                self.assertIn(f'VIProductVersion "{numeric_version}"', script)
                self.assertIn(f'VIFileVersion "{numeric_version}"', script)
                self.assertIn(f'VIAddVersionKey "ProductVersion" "{version}"', script)
                self.assertIn(f'VIAddVersionKey "FileVersion" "{version}"', script)
                self.assertIn(f'InstallDir "$LOCALAPPDATA\\Programs\\{identity.display_name}"', script)
                self.assertIn(r'!define MUI_FINISHPAGE_RUN "$INSTDIR\NyaTerm.exe"', script)
                self.assertIn(
                    f'!define MUI_FINISHPAGE_RUN_TEXT "Launch {identity.display_name}"',
                    script,
                )
                self.assertIn(f'DeleteRegKey HKCU "{identity.windows_registry_key}"', script)
                other_version = "2.0.0-preview.1" if version == "2.0.0" else "2.0.0"
                with self.assertRaises(RuntimeError):
                    verify_native_package.verify_windows_installer_script(script, other_version)
                other = package_native.release_identity(other_version)
                with self.assertRaises(RuntimeError):
                    verify_native_package.verify_windows_installer_script(
                        script + f'\nDeleteRegKey HKCU "{other.windows_registry_key}"', version
                    )

    def test_macos_bundle_and_updater_archive_use_the_same_identity(self) -> None:
        for version in ("2.0.0", "2.0.0-preview.1"):
            with self.subTest(version=version), staged_package("aarch64-apple-darwin") as (root, binary, info):
                identity = package_native.release_identity(version)
                package_native.create_macos_packages(binary, info, version, version)
                bundle = root / "work" / identity.macos_bundle_name
                plist = plistlib.loads((bundle / "Contents" / "Info.plist").read_bytes())
                self.assertEqual(plist["CFBundleDisplayName"], identity.display_name)
                self.assertEqual(plist["CFBundleName"], identity.display_name)
                self.assertEqual(plist["CFBundleIdentifier"], identity.macos_identifier)
                self.assertEqual(plist["CFBundleURLTypes"][0]["CFBundleURLSchemes"], list(identity.url_schemes))
                document = plist["CFBundleDocumentTypes"][0]
                self.assertEqual(document["LSHandlerRank"], "Alternate")
                self.assertEqual(document["CFBundleTypeRole"], "Viewer")
                declaration = plist["UTImportedTypeDeclarations"][0]
                self.assertEqual(document["LSItemContentTypes"], [declaration["UTTypeIdentifier"]])
                self.assertEqual(declaration["UTTypeTagSpecification"]["public.filename-extension"], ["vv"])
                self.assertEqual(declaration["UTTypeTagSpecification"]["public.mime-type"], "application/x-virt-viewer")
                self.assertTrue((root / "work" / "dmg" / identity.macos_bundle_name).is_dir())
                self.assertEqual((root / "work" / "dmg" / "Applications").readlink().as_posix(), "/Applications")
                archive = next((root / "dist").glob("*.tar.gz"))
                with tarfile.open(archive) as handle:
                    self.assertIn(f"{identity.macos_bundle_name}/Contents/MacOS/NyaTerm", handle.getnames())

    def test_base_macos_bundle_signs_mcp_without_optional_native_resources(self) -> None:
        for target in ("x86_64-apple-darwin", "aarch64-apple-darwin"):
            with self.subTest(target=target), staged_package(target) as (root, binary, info):
                with mock.patch.object(package_native, "run") as run:
                    package_native.create_macos_packages(binary, info, "2.0.0", "2.0.0")
                commands = [call.args[0] for call in run.call_args_list]
                self.assertTrue(any(command[0] == "codesign" and command[-1].endswith("nyaterm-mcp") for command in commands))
                with tarfile.open(next((root / "dist").glob("*.tar.gz"))) as archive:
                    self.assertFalse(any("/spice/" in name or "/adb/" in name or "-helper" in name for name in archive.getnames()))
                    binaries = {
                        member.name.removeprefix("NyaTerm.app/Contents/MacOS/")
                        for member in archive.getmembers()
                        if member.isfile() and member.name.startswith("NyaTerm.app/Contents/MacOS/")
                    }
                    self.assertEqual(binaries, {"NyaTerm", "nyaterm-mcp"})

    def test_nsis_base_installer_does_not_own_optional_component_directories(self) -> None:
        with staged_package("x86_64-pc-windows-msvc") as (root, binary, info):
            package_native.create_windows_packages(binary, info, "2.0.0", "2.0.0")
            script = (root / "work/nyaterm-installer.nsi").read_text(encoding="utf-8")
            self.assertNotIn('File "spice', script)
            self.assertNotIn('RMDir "$INSTDIR\\spice', script)
            self.assertFalse((root / "work/windows-installer/spice").exists())
            self.assertFalse((root / "work/windows-installer/adb").exists())

    def test_run_with_retry_retries_transient_command_failures(self) -> None:
        failure = subprocess.CalledProcessError(1, ["hdiutil", "create"])
        with (
            mock.patch.object(package_native, "run", side_effect=[failure, None]) as run,
            mock.patch.object(package_native.time, "sleep") as sleep,
        ):
            package_native.run_with_retry(
                ["hdiutil", "create"], attempts=3, delay_seconds=0.5
            )
        self.assertEqual(run.call_count, 2)
        sleep.assert_called_once_with(0.5)

    def test_linux_formats_use_isolated_package_desktop_icons_and_install_paths(self) -> None:
        for version in ("2.0.0", "2.0.0-preview.1"):
            with self.subTest(version=version), staged_package("x86_64-unknown-linux-gnu") as (root, binary, info):
                identity = package_native.release_identity(version)
                package_native.create_linux_packages(binary, info, version, version)
                control = (root / "work" / "deb" / "DEBIAN" / "control").read_text()
                self.assertIn(f"Package: {identity.desktop_id}\n", control)
                spec = (root / "work" / "rpm" / "rpmbuild" / "SPECS" / "nyaterm.spec").read_text()
                self.assertIn(f"Name: {identity.desktop_id}\n", spec)
                self.assertIn(f"/opt/{identity.desktop_id}\n", spec)
                for payload in (root / "work" / "deb", root / "work" / "rpm" / "payload", root / "work" / "NyaTerm.AppDir"):
                    desktop = payload / "usr" / "share" / "applications" / identity.linux_desktop_file
                    executable = "nyaterm" if payload.name == "NyaTerm.AppDir" else f"/opt/{identity.desktop_id}/nyaterm"
                    verify_native_package.verify_linux_desktop(desktop.read_text(), executable, str(desktop), identity)
                    package_native.spice_associations.verify_linux_mime(
                        (payload / "usr/share/mime/packages" / f"{identity.desktop_id}-spice.xml").read_bytes())
                    for size in package_native.linux_icons.ICON_SIZES:
                        icon = payload / "usr/share/icons/hicolor" / size / "apps" / f"{identity.desktop_id}.png"
                        self.assertTrue(icon.is_file())
                        if os.name == "posix":
                            self.assertEqual(icon.stat().st_mode & 0o777, 0o644)
                    app_root = payload / "usr" / "bin" if payload.name == "NyaTerm.AppDir" else payload / "opt" / identity.desktop_id
                    for name in ("nyaterm", *package_native.helper_bins("x86_64-unknown-linux-gnu")):
                        self.assertTrue((app_root / name).is_file())

    def test_release_tag_is_normalized(self) -> None:
        self.assertEqual(package_native.validate_version("v2.0.0"), "2.0.0")
        self.assertEqual(
            package_native.validate_version("2.0.0-preview.1"),
            "2.0.0-preview.1",
        )

    def test_invalid_or_mismatched_version_is_rejected(self) -> None:
        with self.assertRaises(ValueError):
            package_native.validate_version("release-2")
        with self.assertRaisesRegex(ValueError, "does not match"):
            package_native.validate_version("v2.0.1", "2.0.0")

    def test_snapshot_is_only_allowed_as_an_artifact_label(self) -> None:
        self.assertEqual(
            package_native.validate_artifact_version("main-snapshot"),
            "main-snapshot",
        )
        with self.assertRaises(ValueError):
            package_native.validate_version("main-snapshot")
        with self.assertRaises(ValueError):
            package_native.validate_artifact_version("nightly")
        self.assertEqual(
            package_native.artifact_names(
                "x86_64-pc-windows-msvc", "main-snapshot"
            ),
            {
                "NyaTerm_main-snapshot_windows_x64_portable.zip",
                "NyaTerm_main-snapshot_windows_x64-setup.exe",
            },
        )

    def test_all_release_targets_have_expected_artifact_names(self) -> None:
        expected = {
            "aarch64-apple-darwin": {
                "NyaTerm_2.0.0_macos_arm64.dmg",
                "NyaTerm_2.0.0_macos_arm64.app.tar.gz",
            },
            "x86_64-apple-darwin": {
                "NyaTerm_2.0.0_macos_x64.dmg",
                "NyaTerm_2.0.0_macos_x64.app.tar.gz",
            },
            "aarch64-unknown-linux-gnu": {
                "NyaTerm_2.0.0_linux_arm64.AppImage",
                "NyaTerm_2.0.0_linux_arm64.deb",
                "NyaTerm_2.0.0_linux_arm64.rpm",
            },
            "x86_64-unknown-linux-gnu": {
                "NyaTerm_2.0.0_linux_x64.AppImage",
                "NyaTerm_2.0.0_linux_x64.deb",
                "NyaTerm_2.0.0_linux_x64.rpm",
            },
            "aarch64-pc-windows-msvc": {
                "NyaTerm_2.0.0_windows_arm64_portable.zip",
                "NyaTerm_2.0.0_windows_arm64-setup.exe",
                "NyaTerm_2.0.0_windows_arm64.msi",
            },
            "x86_64-pc-windows-msvc": {
                "NyaTerm_2.0.0_windows_x64_portable.zip",
                "NyaTerm_2.0.0_windows_x64-setup.exe",
                "NyaTerm_2.0.0_windows_x64.msi",
            },
        }
        for target, names in expected.items():
            with self.subTest(target=target):
                self.assertEqual(package_native.artifact_names(target, "v2.0.0"), names)

    def test_release_binary_always_uses_explicit_target_directory(self) -> None:
        with mock.patch.dict("os.environ", {}, clear=True):
            linux = package_native.release_binary_path("x86_64-unknown-linux-gnu")
            windows = package_native.release_binary_path("aarch64-pc-windows-msvc")
        self.assertEqual(
            linux.relative_to(package_native.ROOT_DIR).as_posix(),
            "target/x86_64-unknown-linux-gnu/release/nyaterm",
        )
        self.assertEqual(
            windows.relative_to(package_native.ROOT_DIR).as_posix(),
            "target/aarch64-pc-windows-msvc/release/nyaterm.exe",
        )

    def test_helper_binaries_resolve_beside_the_application(self) -> None:
        self.assertNotIn("nyaterm-rdp-helper", package_native.HELPER_BINS)
        self.assertIn("nyaterm-mcp", package_native.HELPER_BINS)
        with mock.patch.dict("os.environ", {}, clear=True):
            linux = package_native.helper_binary_paths("x86_64-unknown-linux-gnu")
            windows = package_native.helper_binary_paths("aarch64-pc-windows-msvc")
            application = package_native.release_binary_path("x86_64-unknown-linux-gnu")
        self.assertEqual(
            [path.name for path in linux], list(package_native.helper_bins("x86_64-unknown-linux-gnu"))
        )
        self.assertEqual(
            [path.name for path in windows],
            [f"{name}.exe" for name in package_native.helper_bins("aarch64-pc-windows-msvc")],
        )
        for path in linux:
            self.assertEqual(path.parent, application.parent)

    def test_copy_helpers_stages_every_helper_beside_the_application(self) -> None:
        target = "x86_64-unknown-linux-gnu"
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            sources = root / "build"
            destination = root / "package"
            destination.mkdir()
            staged = []
            for path in package_native.helper_binary_paths(target):
                fake = sources / path.name
                fake.parent.mkdir(parents=True, exist_ok=True)
                fake.write_bytes(b"helper")
                staged.append(fake)
            with mock.patch.object(
                package_native, "helper_binary_paths", return_value=staged
            ):
                copied = package_native.copy_helpers(destination, target)
            self.assertEqual(
                sorted(path.name for path in copied),
                sorted(package_native.helper_bins(target)),
            )
            for path in copied:
                self.assertTrue(path.is_file())
                self.assertEqual(path.parent, destination)

    def test_windows_installer_script_installs_and_removes_every_helper(self) -> None:
        target = "x86_64-pc-windows-msvc"
        info = package_native.target_info(target)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with (
                mock.patch.object(package_native, "WORK_DIR", root / "work"),
                mock.patch.object(package_native, "DIST_DIR", root / "dist"),
                mock.patch.object(package_native.prepare_conpty, "STAGING", root / "staging"),
                mock.patch.object(package_native, "run"),
                mock.patch.object(package_native, "helper_binary_paths", return_value=[root / "build" / f"{name}.exe" for name in package_native.helper_bins(target)]),
                mock.patch.object(
                    package_native, "find_makensis", return_value="makensis"
                ),
                mock.patch.object(package_native.windows_msi, "find_wix", return_value="wix"),
            ):
                package_native.WORK_DIR.mkdir(parents=True)
                package_native.DIST_DIR.mkdir(parents=True)
                application = root / "nyaterm.exe"
                application.write_bytes(b"MZ")
                for path in package_native.helper_binary_paths(target):
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(b"MZ")
                for relative in package_native.conpty_files(target):
                    path = root / "staging/resources/windows/conpty" / relative
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_bytes(b"MZ")
                package_native.create_windows_packages(
                    application, info, "2.0.0", "2.0.0"
                )
                script = (
                    package_native.WORK_DIR / "nyaterm-installer.nsi"
                ).read_text(encoding="utf-8")
                with zipfile.ZipFile(
                    package_native.DIST_DIR / "NyaTerm_2.0.0_windows_x64_portable.zip"
                ) as archive:
                    portable_entries = set(archive.namelist())
        for name in package_native.HELPER_BINS:
            filename = f"{name}.exe"
            with self.subTest(helper=filename):
                self.assertRegex(script, rf'File ".*{filename}"')
                self.assertIn(f'Delete "$INSTDIR\\{filename}"', script)
        self.assertNotIn("nyaterm-activex-helper", package_native.HELPER_BINS)
        self.assertIn('Delete "$INSTDIR\\nyaterm-activex-helper.exe"', script)
        self.assertNotIn("NyaTerm-portable/nyaterm-activex-helper.exe", portable_entries)
        for relative in package_native.conpty_files(target):
            self.assertIn(str(relative.name), script)
            self.assertIn(
                f'Delete "$INSTDIR\\conpty\\{package_native.nsis_relative_path(relative)}"',
                script,
            )
            self.assertIn(
                f"NyaTerm-portable/conpty/{relative.as_posix()}", portable_entries
            )
        self.assertIn('Delete "$INSTDIR\\conpty\\LICENSE.txt"', script)
        self.assertIn("NyaTerm-portable/conpty/LICENSE.txt", portable_entries)
        self.assertIn(
            r'WriteRegStr HKCU "Software\Classes\nyaterm" "URL Protocol" ""',
            script,
        )
        self.assertIn(
            r'WriteRegStr HKCU "Software\Classes\nyaterm\shell\open\command" "" "$\"$INSTDIR\NyaTerm.exe$\" $\"%1$\""',
            script,
        )
        self.assertIn(
            r'DeleteRegKey HKCU "Software\Classes\nyaterm"',
            script,
        )
        for scheme in ("nyaterm", "ssh", "mosh", "et", "telnet"):
            self.assertIn(f'ReadRegStr $0 HKCU "Software\\Classes\\{scheme}\\shell\\open\\command" ""', script)
            self.assertIn(f'DeleteRegKey HKCU "Software\\Classes\\{scheme}"', script)
        self.assertIn('StrCmp $0', script)

    def test_linux_desktop_registers_stable_protocols(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "nyaterm.desktop"
            package_native.write_desktop_file(path, "/opt/nyaterm/nyaterm")
            desktop = path.read_text(encoding="utf-8")
        self.assertIn("Exec=/opt/nyaterm/nyaterm %U\n", desktop)
        self.assertIn("MimeType=x-scheme-handler/nyaterm;x-scheme-handler/ssh;x-scheme-handler/mosh;x-scheme-handler/et;x-scheme-handler/telnet;application/x-virt-viewer;\n", desktop)

    def test_deb_dependencies_cover_helper_binaries(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            binaries = [root / "nyaterm", root / "nyaterm-rdp-helper"]
            with (
                mock.patch.object(package_native, "WORK_DIR", root / "work"),
                mock.patch.object(
                    package_native, "require_tool", return_value="dpkg-shlibdeps"
                ),
                mock.patch.object(
                    package_native.subprocess,
                    "check_output",
                    return_value="shlibs:Depends=libc6, libx11-6\n",
                ) as check_output,
            ):
                dependencies = package_native.linux_deb_dependencies(binaries)
        self.assertEqual(dependencies, "libc6, libx11-6")
        command = check_output.call_args.args[0]
        for binary in binaries:
            self.assertIn(str(binary), command)
        self.assertEqual(command.count("-e"), len(binaries))

    def test_release_binary_respects_absolute_cargo_target_dir(self) -> None:
        # Build the absolute path for the running platform: Path("/cache/cargo") has
        # no drive letter, so is_absolute() is False on Windows and the assertion
        # would compare against a path joined onto the repository root instead.
        target_dir = Path(tempfile.gettempdir(), "nyaterm-cargo-target").resolve()
        with mock.patch.dict("os.environ", {"CARGO_TARGET_DIR": str(target_dir)}):
            path = package_native.release_binary_path("x86_64-unknown-linux-gnu")
        self.assertEqual(
            path, target_dir / "x86_64-unknown-linux-gnu" / "release" / "nyaterm"
        )

    def test_platform_package_versions_are_normalized(self) -> None:
        self.assertEqual(package_native.windows_numeric_version("2.4.6-beta.1"), "2.4.6.1")
        self.assertEqual(package_native.linux_rpm_version("2.4.6"), ("2.4.6", "1"))
        self.assertEqual(
            package_native.linux_rpm_version("2.4.6-beta.1"),
            ("2.4.6", "0.beta.1"),
        )

    def test_windows_numeric_version_preserves_prerelease_revision(self) -> None:
        cases = {
            "2.0.0": "2.0.0.0",
            "2.0.0-preview.9": "2.0.0.9",
            "2.0.0-preview.10+build.123": "2.0.0.10",
            "2.0.0+build.123": "2.0.0.0",
            "2.0.0-beta": "2.0.0.0",
            "2.0.0-rc.4.extra": "2.0.0.0",
            "2.0.0-9": "2.0.0.9",
            "65535.65535.65535-preview.65535": "65535.65535.65535.65535",
        }
        for version, numeric in cases.items():
            with self.subTest(version=version):
                self.assertEqual(package_native.windows_numeric_version(version), numeric)

    def test_windows_numeric_version_rejects_word_overflow(self) -> None:
        for version in ("65536.0.0", "2.65536.0", "2.0.65536", "2.0.0-preview.65536"):
            with self.subTest(version=version), self.assertRaisesRegex(ValueError, "65535"):
                package_native.windows_numeric_version(version)

    def test_dpkg_dependency_output_is_parsed(self) -> None:
        output = "ignored=value\nshlibs:Depends=libc6 (>= 2.34), libx11-6\n"
        self.assertEqual(
            package_native.parse_dpkg_dependencies(output),
            "libc6 (>= 2.34), libx11-6",
        )
        with self.assertRaises(RuntimeError):
            package_native.parse_dpkg_dependencies("shlibs:Depends=\n")

    def test_release_documents_include_third_party_notices(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            destination = Path(directory)
            package_native.copy_release_documents(destination, "2.1.0")
            license_text = (destination / "LICENSE").read_text(encoding="utf-8")
            self.assertIn("Third-Party Notices", license_text)
            self.assertIn("fnOS icon", license_text)
            self.assertIn("CC BY 4.0", license_text)
            self.assertIn("https://selfh.st/icons/", license_text)
            self.assertIn("https://github.com/selfhst/icons/blob/main/svg/fnos.svg", license_text)
            self.assertIn("https://creativecommons.org/licenses/by/4.0/", license_text)
            self.assertIn('added width="32" and height="32"', license_text)

    def test_native_icon_resources_have_expected_formats_and_sizes(self) -> None:
        expected_png_sizes = {
            "32x32.png": (32, 32),
            "64x64.png": (64, 64),
            "128x128.png": (128, 128),
            "256x256.png": (256, 256),
            "512x512.png": (512, 512),
        }
        for name, expected_size in expected_png_sizes.items():
            with self.subTest(name=name):
                data = (package_native.ICON_DIR / name).read_bytes()
                self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
                self.assertEqual(struct.unpack(">II", data[16:24]), expected_size)

        self.assertEqual(
            (package_native.ICON_DIR / "icon.icns").read_bytes()[:4], b"icns"
        )
        self.assertEqual(
            (package_native.ICON_DIR / "icon.ico").read_bytes()[:4], b"\0\0\1\0"
        )


if __name__ == "__main__":
    unittest.main()
