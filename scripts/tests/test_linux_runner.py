"""Exercise runner routing, preflight failures and tmux execution without CI hosts."""

from __future__ import annotations

import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest


ROOT = Path(__file__).resolve().parents[2]
BASH = shutil.which("bash")


def workflow_job(filename: str, job: str) -> str:
    workflow = (ROOT / ".github/workflows" / filename).read_text(encoding="utf-8")
    return re.search(rf"^  {job}:\n(.*?)(?=^  [a-z]|\Z)", workflow, re.M | re.S).group(1)


@unittest.skipUnless(BASH and os.name == "posix", "Requires Unix Bash tools")
class LinuxRunnerPolicyTests(unittest.TestCase):
    def test_actual_policy_script_routes_only_trusted_event_and_ref_pairs(self):
        orchestrate = workflow_job("rust.yml", "orchestrate")
        body = orchestrate.split("id: runner-policy\n", 1)[1].split("run: |\n", 1)[1]
        script = textwrap.dedent(body)
        trusted_refs = ("refs/heads/main", "refs/heads/migration/gpui", "refs/heads/migration/standalone-gpui")
        with tempfile.TemporaryDirectory() as temporary:
            output = Path(temporary) / "output"
            summary = Path(temporary) / "summary"
            for event in ("push", "schedule", "workflow_dispatch", "pull_request", "merge_group", "pull_request_target"):
                for ref in (*trusted_refs, "refs/heads/feature", "refs/pull/1/merge", "refs/tags/v1.0"):
                    with self.subTest(event=event, ref=ref):
                        output.write_text("")
                        result = subprocess.run([BASH, "-eu", "-c", script], env={
                            **os.environ, "GITHUB_EVENT_NAME": event, "GITHUB_REF": ref,
                            "GITHUB_OUTPUT": str(output), "GITHUB_STEP_SUMMARY": str(summary),
                        }, capture_output=True, text=True)
                        self.assertEqual(result.returncode, 0, result.stderr)
                        expected = event in {"push", "schedule", "workflow_dispatch"} and ref in trusted_refs
                        self.assertEqual(output.read_text().strip(), f"use_self_hosted_linux={str(expected).lower()}")

    def test_actual_matrix_expression_preserves_non_linux_and_hosted_fallbacks(self):
        matrix = workflow_job("rust-tests.yml", "test")
        expression = matrix.split("runs-on: >-\n", 1)[1].split("\n    timeout-minutes:", 1)[0]
        expression = expression.strip().removeprefix("${{").removesuffix("}}")
        # Only JSON literals, boolean operators and known context substitutions
        # remain; no shell or repository command is evaluated here.
        expression = re.sub(r"fromJSON\('([^']+)'\)", lambda m: repr(json.loads(m[1])), expression)
        expression = expression.replace("&&", " and ").replace("||", " or ")
        hosted = {"linux-x64": "ubuntu-22.04", "linux-desktop": "ubuntu-22.04",
                  "macos-arm64": "macos-15", "macos-desktop": "macos-15",
                  "windows-x64": "windows-2025", "windows-desktop": "windows-2025"}
        for enabled in (False, True):
            for label, image in hosted.items():
                with self.subTest(enabled=enabled, label=label):
                    substituted = expression.replace("inputs.self_hosted_linux", repr(enabled)).replace("matrix.label", repr(label))
                    result = eval(f"({substituted})", {"__builtins__": {}}, {})
                    expected = image
                    if enabled and label in {"linux-x64", "linux-desktop"}:
                        arch, name = ("X64", "nyaterm-x64") if label == "linux-x64" else ("ARM64", "nyaterm-arm64")
                        expected = ["self-hosted", "Linux", arch, name]
                    self.assertEqual(result, expected)

    def test_policy_is_forwarded_to_linux_jobs_and_lightweight_jobs_remain_hosted(self):
        for job in ("lint", "tmux-linux-compatibility"):
            self.assertIn("needs.orchestrate.outputs.use_self_hosted_linux == 'true'", workflow_job("rust.yml", job))
            self.assertIn('["self-hosted", "Linux", "X64", "nyaterm-x64"]', workflow_job("rust.yml", job))
        self.assertIn("self_hosted_linux: ${{ needs.orchestrate.outputs.use_self_hosted_linux == 'true' }}", workflow_job("rust.yml", "test"))
        self.assertIn("runs-on: macos-15", workflow_job("rust.yml", "tmux-macos-compatibility"))
        for job in ("orchestrate", "plugin-sdk", "python", "workflows", "gate"):
            self.assertIn("runs-on: ubuntu-24.04", workflow_job("rust.yml", job))
        lint = workflow_job("rust.yml", "lint")
        self.assertLess(lint.index("actions/setup-python@"), lint.index("python scripts/ci/check_architecture.py"))


@unittest.skipUnless(BASH and os.name == "posix", "Requires Unix Bash tools")
class LinuxRunnerPreflightTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="linux runner ")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.release = self.root / "os-release"
        self.release.write_text('ID=ubuntu\nVERSION_ID="22.04"\n')
        self.env = {**os.environ, "PATH": str(self.bin), "RUNNER_OS": "Linux", "RUNNER_ARCH": "X64",
                    "NYATERM_RUST_TOOLCHAIN_VERSION": "1.100.1", "TEST_RUST_VERSION": "1.100.1",
                    "TEST_RUST_HOST": "x86_64-unknown-linux-gnu", "TEST_AVAILABLE_KIB": str(40 * 1024**2)}
        (self.bin / "awk").symlink_to(shutil.which("awk"))
        self.tool("rustc", 'if [[ $1 == --version ]]; then echo "rustc $TEST_RUST_VERSION (fixture)"; '
                  'else echo "host: $TEST_RUST_HOST"; fi\n')
        self.tool("df", 'printf "Filesystem 1024-blocks Used Available Capacity Mounted\\nfixture 999999999 0 %s 0%% /\\n" "$TEST_AVAILABLE_KIB"\n')
        for name in ("clang", "ld.lld", "make", "pkg-config", "curl", "tar", "sudo"):
            self.tool(name, f"echo '{name} fixture-version'\n")

    def tool(self, name: str, body: str):
        path = self.bin / name
        path.write_text(f"#!{BASH}\nset -eu\n{body}")
        path.chmod(0o755)

    def run_verifier(self, **env):
        return subprocess.run([BASH, str(ROOT / "scripts/ci/verify-linux-runner.sh"), str(self.release)],
                              env={**self.env, **env}, capture_output=True, text=True)

    def test_both_architectures_and_exact_disk_threshold_pass(self):
        for arch, host in (("X64", "x86_64-unknown-linux-gnu"), ("ARM64", "aarch64-unknown-linux-gnu")):
            with self.subTest(arch=arch):
                result = self.run_verifier(RUNNER_ARCH=arch, TEST_RUST_HOST=host)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(host, result.stdout)
                self.assertIn("clang fixture-version", result.stdout)

    def test_wrong_os_and_missing_os_metadata_fail(self):
        for data in ('ID=ubuntu\nVERSION_ID="24.04"\n', 'ID=debian\nVERSION_ID="22.04"\n'):
            with self.subTest(data=data):
                self.release.write_text(data)
                result = self.run_verifier()
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("Expected Ubuntu 22.04", result.stderr)
        self.release.unlink()
        self.assertNotEqual(self.run_verifier().returncode, 0)

    def test_wrong_rust_version_host_and_unknown_architecture_fail(self):
        for env in ({"TEST_RUST_VERSION": "1.99.1"}, {"TEST_RUST_HOST": "aarch64-unknown-linux-gnu"},
                    {"RUNNER_ARCH": "RISCV64"}, {"RUNNER_OS": "Windows"}):
            with self.subTest(env=env):
                self.assertNotEqual(self.run_verifier(**env).returncode, 0)

    def test_insufficient_or_unreadable_disk_space_fails(self):
        for size in (str(40 * 1024**2 - 1), "unavailable"):
            with self.subTest(size=size):
                self.assertNotEqual(self.run_verifier(TEST_AVAILABLE_KIB=size).returncode, 0)

    def test_missing_or_broken_tool_and_password_required_sudo_fail(self):
        (self.bin / "clang").unlink()
        result = self.run_verifier()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("Missing self-hosted Linux tool: clang", result.stderr)
        self.tool("clang", "exit 9\n")
        self.assertNotEqual(self.run_verifier().returncode, 0)
        self.tool("clang", "echo fixture-version\n")
        self.tool("sudo", "exit 1\n")
        self.assertNotEqual(self.run_verifier().returncode, 0)


@unittest.skipUnless(BASH and os.name == "posix", "Requires Unix Bash tools")
class LinuxTmuxExecutionTests(unittest.TestCase):
    def test_versions_share_checkout_and_failure_does_not_skip_later_versions(self):
        with tempfile.TemporaryDirectory(prefix="tmux fixture ") as temporary:
            root = Path(temporary)
            bin_dir = root / "bin"
            bin_dir.mkdir()
            runner_temp = root / "runner-temp"
            runner_temp.mkdir()
            calls = root / "calls.jsonl"
            fixture = textwrap.dedent('''\
                import json, os, pathlib, sys
                name = pathlib.Path(sys.argv[0]).name
                if name == "tar":
                    destination = pathlib.Path(sys.argv[sys.argv.index("-C") + 1])
                    archive = pathlib.Path(sys.argv[2]).name
                    source = destination / archive.removesuffix(".tar.gz")
                    source.mkdir()
                    configure = source / "configure"
                    configure.write_text("#!/bin/sh\\nprefix=${1#--prefix=}\\nmkdir -p \\"$prefix/bin\\"\\nprintf '#!/bin/sh\\\\necho tmux-fixture\\\\n' > \\"$prefix/bin/tmux\\"\\nchmod +x \\"$prefix/bin/tmux\\"\\n")
                    configure.chmod(0o755)
                elif name == "cargo":
                    tmux = os.environ["NYATERM_TEST_TMUX"]
                    assert pathlib.Path(tmux).is_file()
                    with open(os.environ["TEST_CALLS"], "a") as output:
                        output.write(json.dumps({"cwd": os.getcwd(), "tmux": tmux, "args": sys.argv[1:]}) + "\\n")
                    if "tmux-3.4-install" in tmux and os.environ["TEST_FAIL"] == "true":
                        sys.exit(9)
            ''')
            for tool in ("curl", "tar", "make", "cargo"):
                path = bin_dir / tool
                path.write_text(f"#!{sys.executable}\n" + fixture)
                path.chmod(0o755)
            for fail in ("false", "true"):
                with self.subTest(fail=fail):
                    calls.unlink(missing_ok=True)
                    result = subprocess.run([BASH, str(ROOT / "scripts/ci/test-tmux-linux.sh")], cwd=root,
                        env={**os.environ, "PATH": str(bin_dir) + os.pathsep + os.environ["PATH"],
                             "RUNNER_TEMP": str(runner_temp), "TEST_CALLS": str(calls), "TEST_FAIL": fail},
                        capture_output=True, text=True)
                    self.assertEqual(result.returncode, int(fail == "true"), result.stderr)
                    observed = [json.loads(line) for line in calls.read_text().splitlines()]
                    self.assertEqual([Path(row["tmux"]).parent.parent.name for row in observed],
                                     [f"tmux-{version}-install" for version in ("3.2a", "3.4", "3.8")])
                    self.assertTrue(all(row["cwd"] == str(root) for row in observed))
                    self.assertTrue(all(row["args"] == ["test", "-p", "nyaterm-transport", "--lib", "real_tmux", "--locked", "--", "--ignored"] for row in observed))
                    self.assertEqual(list(runner_temp.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
