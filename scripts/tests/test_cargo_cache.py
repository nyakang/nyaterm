"""Exercise runner cache cleanup and diagnostics without a network or real cache."""

from __future__ import annotations

import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/ci/cargo-cache.sh"


@unittest.skipUnless(shutil.which("bash"), "Cache helper requires Bash")
class CargoCacheTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="cargo cache test ")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.home = self.root / "home"
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.env = {
            **os.environ,
            # Isolate the child's home so these tests never touch a real cache.
            "HOME": str(self.home),
            "PATH": str(self.bin) + os.pathsep + os.environ["PATH"],
            "RUNNER_NAME": "release runner 1",
            "RUNNER_OS": "Linux",
            "RUNNER_ARCH": "X64",
            "NYATERM_RUNNER_ENVIRONMENT": "self-hosted",
            "GITHUB_REPOSITORY": "nyakang/nyaterm",
            "GITHUB_ENV": str(self.root / "environment"),
            "GITHUB_STEP_SUMMARY": str(self.root / "summary"),
            "CACHE_KEY": "package-release",
            "CACHE_TARGETS": "x86_64-unknown-linux-gnu",
            "CARGO_HOME": str(self.home / ".cargo"),
            "CARGO_TARGET_DIR": str(self.root / "target"),
            "RUSTC_WRAPPER": "",
            "NYATERM_CACHE_KEY": "1.100.1--test-linux-desktop",
            "NYATERM_CACHE_STARTED": "",
            "TEST_SIZE_KIB": "0",
            "TEST_CALL_LOG": str(self.root / "cargo-calls"),
        }
        self.tool("du", 'printf "%s\\t%s\\n" "$TEST_SIZE_KIB" "$2"\n')
        self.tool("cargo", 'printf "%s\\n" "$CARGO_TARGET_DIR" "$@" >> "$TEST_CALL_LOG"\n')

    def tool(self, name, source):
        path = self.bin / name
        path.write_text("#!/usr/bin/env bash\nset -eu\n" + source, encoding="utf-8")
        path.chmod(0o755)

    def run_helper(self, *args, **env):
        result = subprocess.run(
            ["bash", str(SCRIPT), *args], cwd=self.root, env={**self.env, **env},
            capture_output=True, text=True, encoding="utf-8",
        )
        return result

    def configure(self, **env):
        result = self.run_helper("configure-local", **env)
        self.assertEqual(result.returncode, 0, result.stderr)
        return Path((self.root / "environment").read_text().splitlines()[-1].split("=", 1)[1])

    def summary(self):
        return (self.root / "summary").read_text(encoding="utf-8")

    def test_warm_cache_is_preserved_until_it_exceeds_100_gib(self):
        for size in (0, 79 * 1024**2, 80 * 1024**2, 100 * 1024**2):
            with self.subTest(size=size):
                target = self.configure(TEST_SIZE_KIB=str(size))
                self.assertTrue(target.is_dir())
                self.assertFalse((self.root / "cargo-calls").exists())

    def test_oversized_cache_cleans_only_the_selected_workspace_target(self):
        untouched = self.home / ".cargo/registry/keep"
        untouched.parent.mkdir(parents=True)
        untouched.write_text("dependency")
        other = self.configure(RUNNER_NAME="another runner")
        (other / "keep").write_text("other runner")
        selected = self.configure(TEST_SIZE_KIB=str(100 * 1024**2 + 1))
        self.assertEqual((self.root / "cargo-calls").read_text().splitlines(),
                         [str(selected), "clean", "--workspace"])
        self.assertEqual(untouched.read_text(), "dependency")
        self.assertEqual((other / "keep").read_text(), "other runner")

    def test_cache_paths_are_stable_and_separated_by_runner_platform_and_purpose(self):
        baseline = self.configure()
        self.assertEqual(baseline, self.configure())
        for change in ({"RUNNER_NAME": "second runner"}, {"RUNNER_OS": "Windows"},
                       {"RUNNER_ARCH": "ARM64"}, {"CACHE_KEY": "test-desktop"},
                       {"CACHE_TARGETS": "aarch64-unknown-linux-gnu"},
                       {"GITHUB_REPOSITORY": "nyakang/another"}):
            with self.subTest(change=change):
                self.assertNotEqual(baseline, self.configure(**change))
        self.assertTrue(baseline.is_relative_to(self.home / ".cache/nyaterm-ci"))
        self.assertFalse(baseline.is_relative_to(self.root / "target"))

    def test_repository_path_traversal_is_rejected_before_any_clean(self):
        for repository in ("../nyaterm", "owner/../other", "owner/name\nother", "owner/."):
            with self.subTest(repository=repository):
                result = self.run_helper("configure-local", GITHUB_REPOSITORY=repository,
                                         TEST_SIZE_KIB=str(101 * 1024**2))
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse((self.root / "cargo-calls").exists())

    @unittest.skipIf(os.name == "nt", "Directory symlinks require Windows privileges")
    def test_symlinked_target_is_rejected_before_clean(self):
        target = self.configure()
        target.rmdir()
        outside = self.root / "outside"
        outside.mkdir()
        target.symlink_to(outside, target_is_directory=True)
        result = self.run_helper("configure-local", TEST_SIZE_KIB=str(101 * 1024**2))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("symlinked", result.stderr)
        self.assertFalse((self.root / "cargo-calls").exists())

    def test_focal_cache_isolates_directories_and_resets_when_oversized(self):
        result = self.run_helper("configure-focal", CACHE_TARGETS="x64")
        self.assertEqual(result.returncode, 0, result.stderr)
        root = Path((self.root / "environment").read_text().splitlines()[-1].split("=", 1)[1])
        self.assertTrue(root.is_relative_to(self.home / ".cache/nyaterm-ci"))
        for subdir in ("cargo", "target", "opengl"):
            self.assertTrue((root / subdir).is_dir())
        sentinel = root / "target/stale"
        sentinel.write_text("old")
        cargo_keep = root / "cargo/keep"
        cargo_keep.write_text("registry")
        result = self.run_helper("configure-focal", CACHE_TARGETS="x64",
                                 TEST_SIZE_KIB=str(100 * 1024**2 + 1))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(sentinel.exists())
        self.assertTrue((root / "target").is_dir())
        self.assertEqual(cargo_keep.read_text(), "registry")

    def test_focal_cache_rejects_repository_traversal_and_symlinks(self):
        result = self.run_helper("configure-focal", GITHUB_REPOSITORY="owner/../other",
                                 CACHE_TARGETS="arm64")
        self.assertNotEqual(result.returncode, 0)
        if os.name != "nt":
            result = self.run_helper("configure-focal", CACHE_TARGETS="arm64")
            self.assertEqual(result.returncode, 0, result.stderr)
            root = Path((self.root / "environment").read_text().splitlines()[-1].split("=", 1)[1])
            (root / "target").rmdir()
            outside = self.root / "outside-focal"
            outside.mkdir()
            (root / "target").symlink_to(outside, target_is_directory=True)
            result = self.run_helper("configure-focal", CACHE_TARGETS="arm64",
                                     TEST_SIZE_KIB=str(101 * 1024**2))
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("symlinked", result.stderr)

    def test_hosted_summary_reports_restore_and_directory_sizes(self):
        for directory in (self.home / ".cargo/registry", self.home / ".cargo/git", self.root / "target"):
            directory.mkdir(parents=True)
        result = self.run_helper("report", "restored", NYATERM_RUNNER_ENVIRONMENT="github-hosted",
                                 NYATERM_CACHE_HIT="true", NYATERM_CACHE_RESTORE="success",
                                 NYATERM_CACHE_TARGETS="false", TEST_SIZE_KIB="2048")
        self.assertEqual(result.returncode, 0, result.stderr)
        summary = self.summary()
        self.assertIn("1.100.1--test-linux-desktop", summary)
        self.assertIn("Exact hit: `true`", summary)
        self.assertIn("cache target artifacts: `false`", summary)
        for label in ("registry", "git", "target"):
            self.assertIn(f"| {label} | 2 |", summary)

    def test_unavailable_restore_and_missing_directories_do_not_break_reporting(self):
        result = self.run_helper("report", "restored", NYATERM_RUNNER_ENVIRONMENT="github-hosted",
                                 NYATERM_CACHE_RESTORE="failure")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("Exact hit: `false`; restore: `failure`", self.summary())
        self.assertIn("| target | 0 |", self.summary())

    def test_numeric_sccache_metrics_are_reported_without_endpoints_or_secrets(self):
        self.tool("sccache", """cat <<'STATS'
Compile requests                    136
Compile requests executed            48
Cache hits                           42
Cache misses                          6
Cache hits rate                   87.50 %
Non-cacheable calls                  87
Cache location https://private.invalid/cache?token=fixture-secret
Base directories /private/workspace
STATS
""")
        result = self.run_helper("report", "final", RUSTC_WRAPPER="sccache",
                                 NYATERM_CACHE_STARTED="1")
        self.assertEqual(result.returncode, 0, result.stderr)
        summary = self.summary()
        for metric in ("Compile requests", "Cache hits", "Cache misses", "87.50 %", "Non-cacheable calls"):
            self.assertIn(metric, summary)
        self.assertRegex(summary, r"Elapsed since cache setup: [0-9]+ seconds")
        self.assertNotIn("private", summary + result.stdout + result.stderr)
        self.assertNotIn("fixture-secret", summary + result.stdout + result.stderr)

    def test_unavailable_sccache_and_size_metrics_remain_nonfatal(self):
        self.tool("sccache", "exit 1\n")
        self.tool("du", "exit 1\n")
        (self.root / "target").mkdir()
        result = self.run_helper("report", "final", RUSTC_WRAPPER="sccache")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("statistics unavailable", self.summary())
        self.assertIn("| target | unavailable |", self.summary())


class CargoCacheWorkflowTests(unittest.TestCase):
    def test_hosted_cache_and_wrapper_have_self_hosted_guards_and_safe_fallback(self):
        action = (ROOT / ".github/actions/setup-rust/action.yml").read_text()
        steps = re.split(r"^    - name: ", action, flags=re.M)[1:]
        by_name = {step.splitlines()[0]: step for step in steps}
        self.assertIn("runner.environment == 'self-hosted'", by_name["Configure persistent self-hosted Cargo cache"])
        for name in ("Restore Cargo cache", "Install sccache", "Route rustc through sccache"):
            self.assertIn("runner.environment != 'self-hosted'", by_name[name])
        for name in ("Restore Cargo cache", "Install sccache"):
            self.assertIn("continue-on-error: true", by_name[name])
        self.assertIn("steps.sccache.outcome == 'success'", by_name["Route rustc through sccache"])
        self.assertIn("SCCACHE_GHA_ENABLED=true", by_name["Route rustc through sccache"])
        self.assertIn("SCCACHE_IDLE_TIMEOUT=0", by_name["Route rustc through sccache"])
        self.assertIn("SCCACHE_IGNORE_SERVER_IO_ERROR=1", by_name["Route rustc through sccache"])
        self.assertLess(action.index("- name: Restore Cargo cache"), action.index("- name: Route rustc through sccache"))
        self.assertIn("cache-targets: ${{ inputs.cache-targets }}", by_name["Restore Cargo cache"])
        self.assertIn("steps.toolchain.outputs.version", by_name["Restore Cargo cache"])
        self.assertIn("inputs.targets", by_name["Restore Cargo cache"])
        self.assertIn("inputs.cache-key", by_name["Restore Cargo cache"])
        self.assertIn("refs/heads/migration/standalone-gpui", by_name["Restore Cargo cache"])

    def test_workspace_build_jobs_enable_sccache_and_report_even_on_failure(self):
        # Release packaging relies on rust-cache alone on hosted runners so
        # sccache-gha object entries do not evict target archives inside the
        # 10 GiB repository cache quota.
        for name in ("rust", "rust-tests"):
            with self.subTest(workflow=name):
                workflow = (ROOT / f".github/workflows/{name}.yml").read_text()
                self.assertIn("sccache: 'true'", workflow)
                self.assertIn("if: always() && env.NYATERM_CACHE_STARTED != ''", workflow)
                self.assertIn("uses: ./.github/actions/report-rust-cache", workflow)
        native_package = (ROOT / ".github/workflows/native-package.yml").read_text()
        self.assertNotIn("sccache: 'true'", native_package)
        self.assertIn("if: always() && env.NYATERM_CACHE_STARTED != ''", native_package)
        self.assertIn("uses: ./.github/actions/report-rust-cache", native_package)
        rust = (ROOT / ".github/workflows/rust.yml").read_text()
        for job in ("tmux-linux-compatibility", "tmux-macos-compatibility", "plugin-sdk", "python"):
            block = re.search(rf"^  {job}:\n(.*?)(?=^  [a-z]|\Z)", rust, re.M | re.S).group(1)
            self.assertNotIn("sccache:", block)


if __name__ == "__main__":
    unittest.main()
