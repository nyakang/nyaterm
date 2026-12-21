"""Exercise test coverage and failure propagation without compiling Rust."""

from pathlib import Path
import io
import json
import os
import sys
import tempfile
import unittest
from unittest.mock import patch

from scripts.ci import select_rust_jobs, test_rust
from scripts.tests.test_select_rust_jobs import dependency_closure, manifest_graph


class RustTestRunnerTests(unittest.TestCase):
    def test_unicode_child_output_survives_a_windows_code_page_console(self):
        captured = io.BytesIO()
        console = io.TextIOWrapper(captured, encoding="cp1252", newline="\n")
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            log = root / "unicode.log"
            with patch.object(sys, "stdout", console), patch.object(sys, "stderr", console):
                test_rust.configure_console_output()
                code = test_rust.run_command(
                    [sys.executable, "-c", "import sys; sys.stdout.buffer.write('─ 测试 ✓\\n'.encode('utf-8'))"],
                    root=root, environment=dict(os.environ), log=log,
                )
            console.flush()
            self.assertEqual(code, 0)
            self.assertEqual(captured.getvalue().decode("utf-8"), "─ 测试 ✓\n")
            self.assertEqual(log.read_text(encoding="utf-8"), "─ 测试 ✓\n")
        console.close()

    def fake_runner(self, failures=(), empty=(), missing=()):
        calls = []

        def run(command, *, root, environment, log):
            calls.append(command)
            name = log.stem
            self.assertEqual(environment["RUST_MIN_STACK"], "16777216")
            self.assertEqual(environment["CARGO_PROFILE_TEST_DEBUG"], "0")
            if name == "source_sha":
                text = "a" * 40
            elif name in {"cargo", "rustc"}:
                text = name + " 1.99.1"
            elif name == "nextest":
                text = f"cargo-nextest {test_rust.NEXTEST_VERSION} (fixture)"
            else:
                text = "test result: ok. 0 passed; 0 failed; 0 ignored\n" if name in empty else (
                    "test result: ok. 1 passed; 0 failed; 0 ignored\n")
                if name in {"desktop", "rest", "platform"} and name not in missing:
                    junit = root / "artifacts/nextest" / f"ci-{name}" / "junit.xml"
                    junit.parent.mkdir(parents=True, exist_ok=True)
                    case = "" if name in empty else '<testcase name="fixture"/>'
                    junit.write_text(f"<testsuites><testsuite>{case}</testsuite></testsuites>")
            log.write_text(text, encoding="utf-8")
            return 1 if name in failures else 0

        return run, calls

    def execute(self, suite="full", **options):
        runner, calls = self.fake_runner(**options)
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            result = test_rust.run_suite(suite, root=root, environment={}, runner=runner)
            report = json.loads((root / "artifacts/rust-tests" / suite / "summary.json").read_text())
            return result, report, calls

    def test_cargo_failures_are_classified_without_publishing_panic_details(self):
        log = ("test one ... FAILED\ntest two ... FAILED\n"
               "---- one stdout ----\nassertion failed: private-data\n"
               "test cases::timeout ... ok\n"
               "---- two stdout ----\nwire read timeout for target 2\n")
        self.assertEqual(test_rust.test_failures(log, None), [
            {"name": "one", "kind": "assertion"}, {"name": "two", "kind": "timeout"}])
        self.assertEqual(test_rust.failure_kind("error[E1234]"), "compile")
        self.assertEqual(test_rust.failure_kind("signal: 9"), "process")
        self.assertEqual(test_rust.failure_kind(""), "unknown")

    def test_summary_limits_names_and_omits_junit_output(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            xml = root / "fixture.xml"
            xml.write_text('<testsuite><testcase name="safe::test"><failure message="timeout"/>'
                           '<system-err>private-data</system-err></testcase>'
                           '<testcase name="&lt;private-data&gt;"><error/></testcase></testsuite>')
            failures = test_rust.test_failures("", xml)
            _, report, _ = self.execute(missing=("desktop",))
            stage = report["stages"][0]
            self.assertEqual(stage["failure_kind"], "invalid or missing JUnit")
            stage["failures"] = failures * 10
            test_rust.write_report(root, report, {})
            summary = (root / "summary.md").read_text(encoding="utf-8")
            self.assertIn("safe::test", summary)
            self.assertIn("timeout", summary)
            self.assertIn("5 additional", summary)
            self.assertNotIn("private-data", summary)

    def test_full_runs_both_suites_and_preserves_all_cargo_only_coverage(self):
        result, report, calls = self.execute()
        self.assertEqual(result, 0)
        self.assertEqual([stage["name"] for stage in report["stages"]],
                         ["desktop", "application", "desktop-doc", "rest-fast", "rest", "rest-doc"])
        self.assertIn(["cargo", "test", "-p", "nyaterm-app", "--locked", "--no-fail-fast"], calls)
        fast = next(command for command in calls if "--lib" in command and "--bins" in command)
        for crate in test_rust.FAST_CARGO_CRATES:
            self.assertIn(crate, fast)
        rest = next(command for command in calls if "ci-rest" in command)
        self.assertIn(test_rust.ACP_FEATURE, rest)
        self.assertIn("nyaterm-app", rest)
        self.assertIn("nyaterm-desktop", rest)
        for crate in test_rust.FAST_CARGO_CRATES:
            self.assertIn(crate, rest)
        self.assertEqual(sum("--doc" in command for command in calls), 2)

    def test_platform_suite_runs_only_os_sensitive_crates_without_gpui_desktop_closure(self):
        result, report, calls = self.execute("platform")
        self.assertEqual(result, 0)
        self.assertEqual([stage["name"] for stage in report["stages"]], ["platform"])
        platform_cmd = next(command for command in calls if "ci-platform" in command)
        self.assertIn(test_rust.ACP_FEATURE, platform_cmd)
        for crate in test_rust.PLATFORM_CRATES:
            self.assertIn(crate, platform_cmd)

        known = set(select_rust_jobs.KNOWN_CRATES)
        desktop_pair = {"nyaterm-desktop", "nyaterm-app"}
        fast_set = set(test_rust.FAST_CARGO_CRATES)
        platform_set = set(test_rust.PLATFORM_CRATES)
        self.assertLessEqual(fast_set, known - desktop_pair)
        self.assertLessEqual(platform_set, known - desktop_pair)
        self.assertTrue(fast_set.isdisjoint(platform_set))

        graph = manifest_graph(test_rust.ROOT)
        closure = dependency_closure(graph, platform_set)
        self.assertTrue({"nyaterm-desktop", "nyaterm-app", "nyaterm-ui", "nyaterm-terminal-gpui"}.isdisjoint(closure))

    def test_every_stage_failure_propagates_without_masking_later_stages(self):
        for name in ("desktop", "application", "desktop-doc", "rest-fast", "rest", "rest-doc"):
            with self.subTest(name=name):
                result, report, _ = self.execute(failures=(name,))
                self.assertEqual(result, 1)
                self.assertEqual(len(report["stages"]), 6)
                self.assertEqual([stage["name"] for stage in report["stages"] if stage["exit_code"]], [name])

    def test_missing_or_empty_nextest_results_fail_even_when_command_returns_success(self):
        for options in (
            {"missing": ("desktop",)},
            {"empty": ("rest-fast",)},
            {"empty": ("rest",)},
            {"empty": ("application",)},
        ):
            with self.subTest(options=options):
                result, report, _ = self.execute(**options)
                self.assertEqual(result, 1)
                self.assertEqual(len(report["stages"]), 6)

    def test_zero_doctests_is_valid(self):
        result, _, _ = self.execute(empty=("desktop-doc", "rest-doc"))
        self.assertEqual(result, 0)

    def test_split_suites_exactly_cover_full_without_duplicate_stages(self):
        self.assertEqual(test_rust.stages("full"), test_rust.stages("desktop") + test_rust.stages("rest"))
        for suite in ("desktop", "rest", "platform"):
            self.assertEqual(self.execute(suite)[0], 0)

    def test_missing_tools_report_setup_failure_and_do_not_execute_tests(self):
        result, report, calls = self.execute(failures=("nextest",))
        self.assertEqual(result, 1)
        self.assertIn("nextest", report["error"])
        self.assertFalse(report["stages"])
        self.assertFalse(any("run" in command or "test" in command for command in calls))

    def test_junit_failure_is_not_masked_by_an_incorrect_exit_code(self):
        runner, _ = self.fake_runner()
        def failed_junit(command, **kwargs):
            result = runner(command, **kwargs)
            if kwargs["log"].stem == "desktop":
                path = kwargs["root"] / "artifacts/nextest/ci-desktop/junit.xml"
                path.write_text('<testsuites><testsuite><testcase name="broken"><failure/></testcase></testsuite></testsuites>')
            return result
        with tempfile.TemporaryDirectory() as folder:
            self.assertEqual(test_rust.run_suite("desktop", root=Path(folder), environment={}, runner=failed_junit), 1)


if __name__ == "__main__":
    unittest.main()
