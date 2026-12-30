from __future__ import annotations

import importlib.util
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import textwrap
import unittest
from unittest import mock
from scripts.tests.test_verify_native_package import stage_android_fixture, stage_spice_fixture, fixture_spice_locked_files


SCRIPT = Path(__file__).resolve().parents[1] / "compat/linux-focal/package.py"
spec = importlib.util.spec_from_file_location("focal_package", SCRIPT)
focal = importlib.util.module_from_spec(spec)
spec.loader.exec_module(focal)


class FocalAbiTests(unittest.TestCase):
    def setUp(self):
        # Historical fixtures contain x64 ELF headers, even on the ARM CI host.
        self.machine = mock.patch.object(focal.focal_arch.platform, "machine", return_value="x86_64")
        self.machine.start()
        self.addCleanup(self.machine.stop)

    @unittest.skipUnless(os.name == "posix" and shutil.which("dpkg-deb"), "dpkg-deb required")
    def test_compat_deb_uses_private_launcher_and_complete_readable_icons(self):
        for machine in ("x86_64", "aarch64"):
            with self.subTest(machine=machine):
                self.check_compat_deb(machine)

    def check_compat_deb(self, machine):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            stage = root / "stage"
            stage.mkdir()
            for name in (*focal.BINARIES, "nyaterm-portable", "start-nyaterm.sh"):
                (stage / name).touch()
            output = root / "dist"
            output.mkdir()
            with mock.patch.object(focal, "deb_dependencies", return_value="libc6 (>= 2.31), libudev1") as scan:
                deb = focal.create_deb(stage, output, "2.0.1", machine=machine)
                self.assertEqual([p.name for p in scan.call_args.args[0]], list(focal.BINARIES))
            arch = focal.focal_arch.architecture(machine)
            self.assertEqual(deb.name, "NyaTerm_2.0.1_linux_{}_glibc231.deb".format(arch.artifact))
            self.assertEqual(subprocess.check_output(["dpkg-deb", "-f", str(deb), "Architecture"], text=True).strip(), arch.deb)
            depends = subprocess.check_output(["dpkg-deb", "-f", str(deb), "Depends"], text=True)
            self.assertIn("libudev1", depends)
            self.assertIn("bash", depends)
            extracted = root / "extracted"
            subprocess.run(["dpkg-deb", "--extract", str(deb), str(extracted)], check=True)
            self.assertFalse((extracted / "opt/nyaterm-compat/nyaterm-portable").exists())
            self.assertIn("/opt/nyaterm-compat/start-nyaterm.sh", (extracted / "usr/bin/nyaterm-compat").read_text())
            desktop = (extracted / "usr/share/applications/nyaterm-compat.desktop").read_text()
            self.assertIn("StartupWMClass=NyaTerm\n", desktop)
            self.assertIn("Exec=/usr/bin/nyaterm-compat %U\n", desktop)
            self.assertIn("MimeType=application/x-virt-viewer;", desktop)
            focal.spice_associations.verify_linux_mime(
                (extracted / "usr/share/mime/packages/nyaterm-compat-spice.xml").read_bytes())
            self.assertIn("Actions=SoftwareRendering;\n", desktop)
            self.assertIn("[Desktop Action SoftwareRendering]\n", desktop)
            self.assertIn("Exec=/usr/bin/nyaterm-compat --software %U\n", desktop)
            for size in focal.linux_icons.ICON_SIZES:
                icon = extracted / "usr/share/icons/hicolor" / size / "apps/nyaterm-compat.png"
                self.assertEqual(icon.stat().st_mode & 0o777, 0o644)
                self.assertEqual(struct.unpack(">II", icon.read_bytes()[16:24]), tuple(map(int, size.split("x"))))
            self.assertFalse(deb.with_name(deb.name + ".sha256").exists())

    def test_deb_dependency_scan_includes_helpers_and_fails_without_metadata(self):
        binaries = [Path(name) for name in focal.BINARIES]
        with mock.patch.dict(os.environ, {"LD_LIBRARY_PATH": "/private/mesa"}), \
                mock.patch.object(focal.subprocess, "check_output", return_value="shlibs:Depends=libc6, libssl1.1\n") as scan:
            self.assertEqual(focal.deb_dependencies(binaries), "libc6, libssl1.1")
            args = scan.call_args.args[0]
            self.assertEqual(args[:2], ["dpkg-shlibdeps", "-O"])
            self.assertEqual(args[2:], [arg for p in binaries for arg in ("-e", str(p.resolve()))])
            self.assertNotIn("LD_LIBRARY_PATH", scan.call_args.kwargs["env"])
        for result in ("", "shlibs:Depends=\n"):
            with mock.patch.object(focal.subprocess, "check_output", return_value=result):
                with self.assertRaisesRegex(RuntimeError, "shlibs:Depends"):
                    focal.deb_dependencies(binaries)
        with mock.patch.object(focal.subprocess, "check_output", side_effect=subprocess.CalledProcessError(2, "dpkg-shlibdeps")):
            with self.assertRaises(subprocess.CalledProcessError):
                focal.deb_dependencies(binaries)

    @unittest.skipUnless(os.name == "posix" and shutil.which("g++") and shutil.which("dpkg-shlibdeps"), "Debian ELF tools required")
    def test_real_deb_dependency_scan_captures_helper_only_cpp_runtime(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "helper.cc"
            source.write_text('#include <iostream>\nint main() { std::cout << "helper"; }\n')
            binary = root / "nyaterm-rdp-helper"
            subprocess.run(["g++", str(source), "-o", str(binary)], check=True)
            depends = focal.deb_dependencies([Path("/bin/true"), binary])
            self.assertIn("libstdc++6", depends)
            self.assertIn("libc6", depends)

    @unittest.skipUnless(os.name == "posix" and shutil.which("cc"), "C compiler required")
    def test_egl_adapter_changes_only_desktop_only_config_filter(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            fake = root / "real.c"
            fake.write_text('''
#include <stdlib.h>
const char *eglQueryString(void *display, int key) { return getenv("TEST_EGL_APIS"); }
unsigned int eglChooseConfig(void *display, const int *attrs, void **configs, int size, int *count) {
    *count = attrs[1]; return 1;
}
''')
            subprocess.run(["cc", "-shared", "-fPIC", str(fake), "-o",
                            str(root / "libEGL_nyaterm.so.1")], check=True)
            wrapper = root / "adapter.so"
            subprocess.run(["cc", "-shared", "-fPIC", str(SCRIPT.with_name("egl_desktop.c")),
                            "-ldl", "-lpthread", "-o", str(wrapper)], check=True)
            probe = '''
import ctypes,sys
c=ctypes
f=c.CDLL(sys.argv[1]).eglChooseConfig
f.argtypes=[c.c_void_p,c.POINTER(c.c_int),c.c_void_p,c.c_int,c.POINTER(c.c_int)]
f.restype=c.c_uint
attrs=(c.c_int*3)(0x3040,4,0x3038)
count=c.c_int()
assert f(None,attrs,None,0,c.byref(count)) == 1
print(count.value)
'''
            for apis, expected in (("OpenGL", "8"), ("OpenGL OpenGL_ES", "4"),
                                   ("OpenGL_ES", "4"), ("", "4")):
                with self.subTest(apis=apis):
                    # setup-python can require LD_LIBRARY_PATH for libpython.
                    # Prefer the fake EGL library without hiding that runtime.
                    library_path = os.pathsep.join(filter(None, (
                        str(root), os.environ.get("LD_LIBRARY_PATH"),
                    )))
                    actual = subprocess.check_output(
                        [sys.executable, "-c", probe, str(wrapper)], text=True,
                        env=dict(os.environ, LD_LIBRARY_PATH=library_path, TEST_EGL_APIS=apis))
                    self.assertEqual(actual.strip(), expected)

    def test_version_limits_include_patch_level_and_private_abi(self):
        self.assertEqual(focal.check_versions("Name: GLIBC_2.31\nName: GLIBCXX_3.4.28"),
                         ["GLIBCXX_3.4.28", "GLIBC_2.31"])
        # Never compare versions as strings (2.9 is older than 2.31).
        focal.check_versions("Name: GLIBC_2.9")
        for version in ("GLIBC_2.32", "GLIBC_2.34", "GLIBC_2.100", "GLIBCXX_3.4.29",
                        "CXXABI_1.3.13", "GLIBC_PRIVATE", "GLIBC_ABI_DT_RELR"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                focal.check_versions("Name: GLIBC_2.31\nName: " + version)

    def test_missing_version_information_is_not_a_pass(self):
        with self.assertRaises(ValueError):
            focal.check_versions("No version information found")

    def test_gate_rejects_new_sonames_build_rpaths_and_unresolved_glib_symbols(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "nyaterm"
            header = bytearray(20)
            header[:6] = b"\x7fELF\x02\x01"
            struct.pack_into("<H", header, 18, 62)
            binary.write_bytes(header)
            interpreter = "[Requesting program interpreter: /lib64/ld-linux-x86-64.so.2]"
            for dynamic, linkage in (
                ("(NEEDED) Shared library: [libssl.so.3]", ""),
                ("(NEEDED) Shared library: [libcairo.so.3]", ""),
                ("(RUNPATH) Library runpath: [/workspace/build]", ""),
                ("(NEEDED) Shared library: [libc.so.6]", "undefined symbol: g_memdup2"),
                ("(NEEDED) Shared library: [libc.so.6]", "libffi.so.8 => not found"),
            ):
                with self.subTest(dynamic=dynamic, linkage=linkage):
                    with mock.patch.object(focal, "command", side_effect=[
                            "Name: GLIBC_2.31", interpreter, dynamic, linkage]):
                        with self.assertRaises(ValueError):
                            focal.audit(binary)

    def test_gate_rejects_non_x64_elf(self):
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "nyaterm"
            binary.write_bytes(b"MZ" + bytes(18))
            with self.assertRaisesRegex(ValueError, "ELF64 x86_64"):
                focal.audit(binary)

    def test_each_architecture_requires_its_own_elf_and_system_loader(self):
        needed = ["libc.so.6", "libgtk-3.so.0", "libcairo-gobject.so.2", "libcairo.so.2", "libpango-1.0.so.0"]
        dynamic = "\n".join(f"(NEEDED) Shared library: [{name}]" for name in needed)
        linkage = "\n".join(f"{name} => /lib/{name}" for name in needed)
        with tempfile.TemporaryDirectory() as directory:
            binary = Path(directory) / "nyaterm"
            for machine, arch in focal.focal_arch.ARCHITECTURES.items():
                header = bytearray(20)
                header[:6] = b"\x7fELF\x02\x01"
                struct.pack_into("<H", header, 18, arch.elf_machine)
                binary.write_bytes(header)
                with self.subTest(machine=machine), mock.patch.object(focal, "command", side_effect=[
                    "Name: GLIBC_2.31", "[Requesting program interpreter: {}]".format(arch.interpreter),
                    dynamic, linkage,
                ]):
                    report = focal.audit(binary, machine=machine)
                    self.assertEqual(report["versions"], ["GLIBC_2.31"])
                    self.assertEqual(report["needed"], needed)
                other = "aarch64" if machine == "x86_64" else "x86_64"
                with self.assertRaisesRegex(ValueError, "ELF64"):
                    focal.audit(binary, machine=other)
                with mock.patch.object(focal, "command", side_effect=["Name: GLIBC_2.31", "wrong loader"]):
                    with self.assertRaisesRegex(ValueError, "system .* loader"):
                        focal.audit(binary, machine=machine)

    def test_opengl_rejects_libraries_for_the_other_architecture(self):
        with tempfile.TemporaryDirectory() as directory:
            runtime = Path(directory)
            for name in ("lib/libEGL.so.1", "lib/libEGL_nyaterm.so.1",
                         "share/glvnd/egl_vendor.d/50_mesa.json", "packages.json", "licenses"):
                path = runtime / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.touch()
            header = bytearray(20)
            header[:6] = b"\x7fELF\x02\x01"
            struct.pack_into("<H", header, 18, 62)
            (runtime / "lib/libEGL.so.1").write_bytes(header)
            with self.assertRaisesRegex(ValueError, "ELF64 aarch64"):
                focal.audit_opengl(runtime, machine="aarch64")

    @unittest.skipUnless(os.name == "posix" and shutil.which("cc") and shutil.which("readelf"), "native ELF tools required")
    def test_real_compiler_output_cannot_hide_new_glibc_requirement(self):
        with tempfile.TemporaryDirectory() as directory:
            source = Path(directory) / "hello.c"
            source.write_text("int main(void) { return 0; }\n")
            binary = Path(directory) / "hello"
            subprocess.run(["cc", str(source), "-o", str(binary)], check=True)
            versions = focal.command("readelf", "--version-info", "--wide", str(binary))
            if "GLIBC_2.34" in versions:
                with self.assertRaisesRegex(ValueError, "GLIBC_2.34"):
                    focal.audit(binary, machine=os.uname().machine)
            else:
                self.assertIn("libc.so.6", focal.audit(binary, machine=os.uname().machine)["needed"])

    @unittest.skipUnless(os.name == "posix", "POSIX package permissions required")
    def test_archive_is_slim_and_helpers_are_separate_components(self):
        for machine in ("x86_64", "aarch64"):
            with self.subTest(machine=machine), mock.patch.object(focal.focal_arch.platform, "machine", return_value=machine):
                self.check_archive(machine)

    def check_archive(self, machine):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name in (*focal.BINARIES, *["nyaterm-" + component + "-helper" for component in ("spice", "rdp", "vnc", "android")]):
                (root / name).write_bytes(name.encode())
                (root / name).chmod(0o600)
            runtime = root / "opengl"
            runtime.mkdir()
            stage_android_fixture(root, "x86_64-unknown-linux-gnu")
            stage_spice_fixture(root, "x86_64-unknown-linux-gnu")
            with mock.patch.dict(os.environ, {"NYATERM_COMPONENT_BUILD_ID": "a" * 40}), \
                    mock.patch.object(focal.os, "confstr", return_value="glibc 2.31"), \
                    mock.patch.object(focal, "audit", side_effect=lambda p, **kwargs: {"name": p.name}), \
                    mock.patch.object(focal.subprocess, "run"), \
                    mock.patch.object(focal.spice_release, "locked_files", side_effect=fixture_spice_locked_files), \
                    mock.patch.object(focal, "command", side_effect=spice_elf_output), \
                    mock.patch.object(focal, "audit_opengl", return_value=[]):
                previous_umask = os.umask(0o077)
                try:
                    archive = focal.create_package(root, root / "dist", "2.0.0", runtime)
                finally:
                    os.umask(previous_umask)
            with tarfile.open(archive) as handle:
                arch = focal.focal_arch.architecture(machine)
                prefix = "NyaTerm_2.0.0_linux_{}_glibc231/".format(arch.artifact)
                for member in handle.getmembers():
                    self.assertEqual((member.uid, member.gid, member.uname, member.gname),
                                     (0, 0, "root", "root"))
                    if member.isdir():
                        self.assertEqual(member.mode, 0o755)
                    elif member.isfile():
                        executable = Path(member.name).name in (*focal.BINARIES, "adb", "start-nyaterm.sh", "diagnose.sh")
                        self.assertEqual(member.mode, 0o755 if executable else 0o644)
                for name in (*focal.BINARIES, "nyaterm-portable", "diagnose.sh", "LICENSE",
                             "OFFLINE-README.zh-CN.md", "abi-report.json", "start-nyaterm.sh",
                             "opengl/opengl-lock.txt", "opengl/egl_desktop.c"):
                    self.assertIn(prefix + name, handle.getnames())
                report = json.load(handle.extractfile(prefix + "abi-report.json"))
                self.assertEqual(report["target"], arch.target)
                self.assertEqual(handle.extractfile(prefix + "opengl/opengl-lock.txt").read(),
                                 SCRIPT.with_name(arch.runtime_lock).read_bytes())
                self.assertNotIn(prefix + "spice/SOURCE.json", handle.getnames())
                self.assertNotIn(prefix + "android-resources.json", handle.getnames())
                self.assertEqual(len(report["binaries"]), 2)
                self.assertEqual(report["android_runtime"], [])
                self.assertEqual(report["spice_runtime"], [])
            self.assertEqual(list((root / "dist").glob("*_component_*.zip")), [])
            self.assertFalse(archive.with_name(archive.name + ".sha256").exists())

    def test_packaging_refuses_validation_on_newer_host(self):
        with mock.patch.object(focal.os, "confstr", return_value="glibc 2.41", create=True):
            with self.assertRaisesRegex(ValueError, "glibc 2.31"):
                focal.create_package(Path("missing"), Path("dist"), "2.0.0", Path("missing"))

    def test_spice_private_closure_rejects_new_abi_external_dependencies_and_build_paths(self):
        cases = (
            ("Name: GLIBC_2.34", None, None, "exceeds focal"),
            (None, "(RUNPATH) Library runpath: [/builder/lib]", None, "non-relocatable"),
            (None, "(RUNPATH) Library runpath: [$ORIGIN/..]\n(NEEDED) Shared library: [libmissing.so.1]", None, "incomplete SPICE"),
            (None, None, "undefined symbol: g_memdup2", "unresolved SPICE"),
        )
        for version, dynamic, linkage, error in cases:
            with self.subTest(error=error), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                stage_spice_fixture(root, "x86_64-unknown-linux-gnu")
                def output(*args, **kwargs):
                    if args[0] == "ldd" and linkage is not None:
                        return linkage
                    if "--version-info" in args and version is not None:
                        return "Version needs section\n" + version
                    if "--dynamic" in args and dynamic is not None:
                        return dynamic
                    return spice_elf_output(*args, **kwargs)
                with mock.patch.object(focal.spice_release, "locked_files", side_effect=fixture_spice_locked_files), \
                        mock.patch.object(focal, "command", side_effect=output), self.assertRaisesRegex(ValueError, error):
                    focal.stage_spice(root, root / "stage")


def spice_elf_output(*args, **kwargs):
    if "--version-info" in args:
        return "Version needs section\nName: GLIBC_2.31"
    if "--dynamic" in args:
        path = Path(args[-1])
        origin = "$ORIGIN" if path.parent.name == "spice" else "$ORIGIN/.."
        return "(RUNPATH) Library runpath: [" + origin + "]\n(NEEDED) Shared library: [libc.so.6]"
    if args[0] == "ldd":
        return "libc.so.6 => /lib/x86_64-linux-gnu/libc.so.6"
    raise AssertionError(args)


@unittest.skipUnless(os.name == "posix" and shutil.which("bash"), "POSIX bash required")
class FocalOpenGLCacheTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.scripts = self.root / "scripts/compat/linux-focal"
        self.scripts.mkdir(parents=True)
        shutil.copy2(SCRIPT.with_name("prepare-opengl.sh"), self.scripts)
        for name in ("opengl-lock.txt", "opengl-tools-lock.txt", "opengl-arm64-lock.txt", "opengl-tools-arm64-lock.txt"):
            (self.scripts / name).write_text("initial " + name)
        tools = self.root / "target/linux-focal/opengl-tools/x86_64"
        tools.mkdir(parents=True)
        mamba = tools / "micromamba"
        mamba.write_text("#!" + sys.executable + "\n" + textwrap.dedent('''\
            import os, pathlib, sys
            args = sys.argv
            prefix = pathlib.Path(args[args.index('-p') + 1])
            lock = args[args.index('--file') + 1]
            with open(os.environ['CREATE_LOG'], 'a') as log:
                log.write(lock + '\\n')
            (prefix / 'conda-meta').mkdir(parents=True)
            (prefix / 'lib').mkdir()
            (prefix / 'lib/libEGL.so.1').write_bytes(b'fixture')
            (prefix / 'bin').mkdir()
            tool = prefix / 'bin/patchelf'
            tool.write_text('#!/bin/sh\\nexit 0\\n')
            tool.chmod(0o755)
            '''))
        mamba.chmod(0o755)
        arm_tools = tools.with_name("aarch64")
        arm_tools.mkdir()
        shutil.copy2(mamba, arm_tools / "micromamba")
        (self.scripts / "prepare_opengl.py").write_text(textwrap.dedent('''\
            import pathlib, shutil, sys
            source, output = map(pathlib.Path, sys.argv[1:])
            shutil.rmtree(output, ignore_errors=True)
            shutil.copytree(source / 'lib', output / 'lib')
            '''))
        fake_bin = self.root / "bin"
        fake_bin.mkdir()
        uname = fake_bin / "uname"
        uname.write_text('#!/bin/sh\nprintf "%s\\n" "${FAKE_MACHINE:-x86_64}"\n')
        uname.chmod(0o755)
        cc = fake_bin / "cc"
        cc.write_text('#!/bin/sh\nfor arg do output="$arg"; done\ntouch "$output"\n')
        cc.chmod(0o755)
        self.log = self.root / "creates.log"
        self.env = dict(os.environ, PATH=str(fake_bin) + os.pathsep + os.environ["PATH"],
                        CREATE_LOG=str(self.log))
        for key in ("NYATERM_OPENGL_RUNTIME", "NYATERM_PATCHELF"):
            self.env.pop(key, None)

    def prepare(self, **settings):
        return subprocess.run(["bash", str(self.scripts / "prepare-opengl.sh")],
                              env=dict(self.env, **settings), text=True, capture_output=True)

    def test_invalid_micromamba_archive_leaves_no_cached_tool(self):
        tools = self.root / "target/linux-focal/opengl-tools/x86_64"
        (tools / "micromamba").unlink()
        curl = self.root / "bin/curl"
        curl.write_text('#!/bin/sh\nfor arg do output="$arg"; done\nprintf corrupt > "$output"\n')
        curl.chmod(0o755)
        result = self.prepare()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("micromamba.tar.bz2: FAILED", result.stdout)
        self.assertEqual(list(tools.iterdir()), [])
        self.assertFalse(self.log.exists())

    def test_both_locks_invalidate_only_the_corresponding_cached_environment(self):
        for changed, count in ((None, 2), (None, 2), ("opengl-lock.txt", 3),
                               ("opengl-tools-lock.txt", 4)):
            with self.subTest(changed=changed, count=count):
                if changed:
                    (self.scripts / changed).write_text("changed " + changed)
                result = self.prepare()
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(len(self.log.read_text().splitlines()), count)

    def test_unverified_external_environment_is_rejected_without_modification(self):
        external = self.root / "external"
        (external / "conda-meta").mkdir(parents=True)
        sentinel = external / "keep"
        sentinel.write_text("untouched")
        result = self.prepare(NYATERM_OPENGL_RUNTIME=str(external))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("mismatched OpenGL cache", result.stderr)
        self.assertEqual(sentinel.read_text(), "untouched")
        self.assertFalse(self.log.exists())

    def test_arm64_uses_separate_locks_and_never_reuses_x64_tools(self):
        self.assertEqual(self.prepare().returncode, 0)
        result = self.prepare(FAKE_MACHINE="aarch64")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.log.read_text().splitlines(), [
            "scripts/compat/linux-focal/opengl-lock.txt",
            "scripts/compat/linux-focal/opengl-tools-lock.txt",
            "scripts/compat/linux-focal/opengl-arm64-lock.txt",
            "scripts/compat/linux-focal/opengl-tools-arm64-lock.txt",
        ])
        result = self.prepare(FAKE_MACHINE="armv7l")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Unsupported", result.stderr)

    def test_external_opengl_cache_persists_tools_outside_checkout_output(self):
        external_cache = self.root / "persistent-opengl-cache"
        tools = external_cache / "opengl-tools/x86_64"
        tools.mkdir(parents=True)
        shutil.copy2(self.root / "target/linux-focal/opengl-tools/x86_64/micromamba", tools / "micromamba")
        result = self.prepare(NYATERM_FOCAL_OPENGL_CACHE=str(external_cache))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((self.root / "target/linux-focal/opengl/lib/libEGL.so.1").is_file())
        self.assertTrue(any(external_cache.glob("opengl-env-*")))
        self.assertEqual(len(self.log.read_text().splitlines()), 2)
        second = self.prepare(NYATERM_FOCAL_OPENGL_CACHE=str(external_cache))
        self.assertEqual(second.returncode, 0, second.stderr)
        self.assertEqual(len(self.log.read_text().splitlines()), 2)


if __name__ == "__main__":
    unittest.main()
