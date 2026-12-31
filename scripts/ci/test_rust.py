"""Run the same complete Rust test suites locally, in CI and before releases."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parents[2]
NEXTEST_VERSION = "0.9.152"
TEST_ENV = {
    "CARGO_TERM_COLOR": "never",
    "CARGO_INCREMENTAL": "0",
    "CARGO_PROFILE_DEV_DEBUG": "0",
    "CARGO_PROFILE_TEST_DEBUG": "0",
    "RUST_MIN_STACK": "16777216",
    "RUST_TEST_THREADS": "4",
    "RUST_BACKTRACE": "1",
}
ACP_FEATURE = "nyaterm-agent-client/test-support"

# Pure in-memory crates without process-global state mutations, sockets, child
# daemons, GPUI windows, or nextest test-group overrides. Running them inside
# Cargo's single-process test binaries avoids thousands of process spawns.
FAST_CARGO_CRATES = (
    "nyaterm-ai-gpui",
    "nyaterm-automation-runtime",
    "nyaterm-completion-runtime",
    "nyaterm-core",
    "nyaterm-executor",
    "nyaterm-file-browser-gpui",
    "nyaterm-mcp-protocol",
    "nyaterm-mosh",
    "nyaterm-networktools-gpui",
    "nyaterm-otp",
    "nyaterm-plugin-api",
    "nyaterm-preview",
    "nyaterm-recording",
    "nyaterm-remote-monitor-gpui",
    "nyaterm-settings-gpui",
    "nyaterm-terminal",
    "nyaterm-terminal-gpui",
    "nyaterm-commands-gpui",
    "nyaterm-tunnels-gpui",
    "nyaterm-workspace-gpui",
    "nyaterm-remote-desktop-gpui",
)

# OS-sensitive crates exercised on Windows and macOS during fast PR/push runs
# (PTY/ConPTY, local FS, native keyrings, ActiveX/COM, WKWebView/WebView2, X11,
# ADB, Wasmtime host, process trees, updater replacement, and system locale).
PLATFORM_CRATES = (
    "nyaterm-agent-client",
    "nyaterm-android",
    "nyaterm-browser",
    "nyaterm-files",
    "nyaterm-i18n",
    "nyaterm-mcp-host",
    "nyaterm-plugin-host",
    "nyaterm-store",
    "nyaterm-transport",
    "nyaterm-updater",
    "nyaterm-windows-rdp",
    "nyaterm-x11",
)


def _package_args(flag: str, crates: tuple[str, ...]) -> tuple[str, ...]:
    return tuple(item for crate in crates for item in (flag, crate))


@dataclass(frozen=True)
class Stage:
    name: str
    arguments: tuple[str, ...]
    junit: str | None = None
    require_tests: bool = False


def configure_console_output() -> None:
    # Windows redirects Python output using the system code page by default.
    # nextest's Unicode separators and test diagnostics must survive log forwarding.
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")


def stages(suite: str) -> list[Stage]:
    result = []
    if suite in {"desktop", "full"}:
        result.extend([
            Stage("desktop", ("nextest", "run", "-p", "nyaterm-desktop", "--locked",
                              "--profile", "ci-desktop", "--retries", "0", "--no-fail-fast",
                              "--no-tests", "fail"), "ci-desktop", True),
            # cargo test retains all application targets, including panic_report's
            # custom harness, which cannot be enumerated by nextest.
            Stage("application", ("test", "-p", "nyaterm-app", "--locked", "--no-fail-fast"),
                  require_tests=True),
            Stage("desktop-doc", ("test", "-p", "nyaterm-desktop", "--doc", "--locked", "--no-fail-fast")),
        ])
    if suite in {"rest", "full"}:
        fast_packages = _package_args("-p", FAST_CARGO_CRATES)
        isolated_selection = (
            "--workspace", "--exclude", "nyaterm-desktop", "--exclude", "nyaterm-app",
            *_package_args("--exclude", FAST_CARGO_CRATES), "--features", ACP_FEATURE, "--locked",
        )
        doc_selection = (
            "--workspace", "--exclude", "nyaterm-desktop", "--exclude", "nyaterm-app",
            "--features", ACP_FEATURE, "--locked",
        )
        result.extend([
            Stage("rest-fast", ("test", *fast_packages, "--lib", "--bins", "--tests",
                                "--locked", "--no-fail-fast"), require_tests=True),
            Stage("rest", ("nextest", "run", *isolated_selection, "--profile", "ci-rest",
                           "--retries", "0", "--no-fail-fast", "--no-tests", "fail"), "ci-rest", True),
            Stage("rest-doc", ("test", *doc_selection, "--doc", "--no-fail-fast")),
        ])
    if suite == "platform":
        platform_selection = (*_package_args("-p", PLATFORM_CRATES), "--features", ACP_FEATURE, "--locked")
        result.append(
            Stage("platform", ("nextest", "run", *platform_selection, "--profile", "ci-platform",
                               "--retries", "0", "--no-fail-fast", "--no-tests", "fail"), "ci-platform", True),
        )
    if not result:
        raise ValueError(f"unknown test suite: {suite}")
    return result


def run_command(command: list[str], *, root: Path, environment: dict[str, str], log: Path) -> int:
    """Stream output without a shell; every stage owns a separate diagnostic log."""
    with log.open("w", encoding="utf-8") as output:
        try:
            process = subprocess.Popen(command, cwd=root, env=environment, stdout=subprocess.PIPE,
                                       stderr=subprocess.STDOUT, text=True, encoding="utf-8", errors="replace")
        except OSError as error:
            output.write(f"Cannot start {command[0]}: {error}\n")
            return 127
        try:
            for line in process.stdout:
                output.write(line)
                output.flush()
                print(line, end="", flush=True)
            return process.wait()
        except BaseException:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
            raise
        finally:
            process.stdout.close()


def counts_from_log(log: str) -> dict[str, int]:
    matches = re.findall(r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored", log)
    return {name: sum(int(row[index]) for row in matches)
            for index, name in enumerate(("passed", "failed", "skipped"))}


def counts_from_junit(path: Path) -> dict[str, int]:
    root = ET.parse(path).getroot()
    cases = list(root.iter("testcase"))
    failed = sum(case.find("failure") is not None or case.find("error") is not None for case in cases)
    skipped = sum(case.find("skipped") is not None for case in cases)
    return {"passed": len(cases) - failed - skipped, "failed": failed, "skipped": skipped}


def failure_kind(text: str) -> str:
    # Only publish a fixed label. Panic messages and command output may contain user data.
    for label, pattern in (
        ("compile", r"error\[E\d+\]|error: could not compile"),
        ("process", r"signal: \d+|abnormal exit|process didn't exit successfully"),
        ("timeout", r"\b(?:timed out|timeout|deadline exceeded|before the test deadline)\b"),
        ("assertion", r"assertion .*failed|assertion failed"),
    ):
        if re.search(pattern, text, re.I):
            return label
    return "unknown"


def test_failures(log: str, junit: Path | None) -> list[dict[str, str]]:
    if junit:
        failures = []
        for case in ET.parse(junit).getroot().iter("testcase"):
            for problem in case:
                if problem.tag in ("error", "failure"):
                    detail = " ".join([*problem.attrib.values(), *case.itertext()])
                    failures.append({"name": case.get("name", "unknown"), "kind": failure_kind(detail)})
                    break
        return failures
    failed_names = re.findall(r"^test (.+) \.\.\. FAILED$", log, re.M)
    failures = []
    for name in failed_names:
        section = re.search(rf"^---- {re.escape(name)} stdout ----\n(.*?)(?=^---- .+ stdout ----$|^test result:|^test .+ \.\.\. (?:ok|FAILED|ignored)$|\Z)", log, re.M | re.S)
        failures.append({"name": name, "kind": failure_kind(section.group(1) if section else "")})
    return failures


def write_report(directory: Path, report: dict, environment: dict[str, str]) -> None:
    (directory / "summary.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    lines = [f"## Rust tests ({report['suite']})", "", f"Source: `{report['source_sha']}`", "",
             "| Stage | Exit | Passed | Failed | Skipped | Seconds |",
             "| --- | ---: | ---: | ---: | ---: | ---: |"]
    for stage in report["stages"]:
        counts = stage["counts"]
        lines.append(f"| {stage['name']} | {stage['exit_code']} | {counts['passed']} | "
                     f"{counts['failed']} | {counts['skipped']} | {stage['seconds']:.1f} |")
    lines.extend(["", f"Platform: {report['platform']}"])
    for stage in report["stages"]:
        if not stage["exit_code"]:
            continue
        lines.extend(["", f"### {stage['name']} ({stage['failure_kind']})"])
        failures = stage["failures"]
        for failure in failures[:15]:
            name = failure["name"]
            if not re.fullmatch(r"[\w:]{1,240}", name):
                name = "see test artifact"
            lines.append(f"- `{name}` — {failure['kind']}")
        if len(failures) > 15:
            lines.append(f"- {len(failures) - 15} additional failures in the test artifact")
    if report.get("error"):
        lines.extend(["", report["error"]])
    lines.extend(["", "Cargo custom harness scenarios are represented by their stage exit status.", ""])
    summary = "\n".join(lines)
    (directory / "summary.md").write_text(summary, encoding="utf-8")
    if path := environment.get("GITHUB_STEP_SUMMARY"):
        with open(path, "a", encoding="utf-8") as output:
            output.write(summary)


def run_suite(suite: str, *, root: Path = ROOT, output: Path | None = None,
              environment: dict[str, str] | None = None, runner=run_command) -> int:
    configure_console_output()
    env = dict(os.environ if environment is None else environment)
    env.update(TEST_ENV)
    # A runner's interactive preferences must not override the checked-in caps.
    env.pop("NEXTEST_TEST_THREADS", None)
    directory = output or root / "artifacts" / "rust-tests" / suite
    directory.mkdir(parents=True, exist_ok=True)
    report = {"platform": sys.platform, "suite": suite, "source_sha": "unknown", "versions": {}, "stages": []}
    failed = False
    try:
        probes = {"source_sha": ["git", "rev-parse", "HEAD"], "rustc": ["rustc", "--version"],
                  "cargo": ["cargo", "--version"], "nextest": ["cargo", "nextest", "--version"]}
        for name, command in probes.items():
            log = directory / f"{name}.log"
            if runner(command, root=root, environment=env, log=log) != 0:
                raise ValueError(f"Required tool/source probe failed: {name}; see {log.name}")
            value = log.read_text(encoding="utf-8").strip()
            if name == "source_sha":
                if not re.fullmatch(r"[0-9a-f]{40}", value):
                    raise ValueError("Cannot resolve a full source SHA")
                report["source_sha"] = value
            else:
                report["versions"][name] = value
        if not report["versions"]["nextest"].startswith(f"cargo-nextest {NEXTEST_VERSION} "):
            raise ValueError(f"Install cargo-nextest {NEXTEST_VERSION} before running this suite")
        for stage in stages(suite):
            log = directory / f"{stage.name}.log"
            junit = root / "artifacts" / "nextest" / stage.junit / "junit.xml" if stage.junit else None
            if junit:
                junit.unlink(missing_ok=True)
            started = time.monotonic()
            code = runner(["cargo", *stage.arguments], root=root, environment=env, log=log)
            text = log.read_text(encoding="utf-8")
            counts = counts_from_log(text)
            error = None
            junit_valid = False
            if junit:
                try:
                    counts = counts_from_junit(junit)
                    shutil.copyfile(junit, directory / f"{stage.name}.xml")
                    junit_valid = True
                except (OSError, ET.ParseError) as problem:
                    error = f"Missing or invalid nextest JUnit report: {type(problem).__name__}"
            if counts["failed"] or (stage.require_tests and counts["passed"] + counts["failed"] == 0):
                error = error or "Failed tests or unexpectedly empty test suite"
            if error:
                code = code or 1
            failures = test_failures(text, junit if junit_valid else None)
            kind = failure_kind(text) if code else None
            if failures:
                kind = "tests"
            elif junit and not junit_valid and kind not in ("compile", "process"):
                kind = "invalid or missing JUnit"
            report["stages"].append({"name": stage.name, "command": ["cargo", *stage.arguments],
                                      "exit_code": code, "seconds": time.monotonic() - started,
                                      "counts": counts, "error": error, "failed_tests": [item["name"] for item in failures],
                                      "failures": failures, "failure_kind": kind})
            failed |= code != 0
            # Persist partial results even if the job is cancelled during a later stage.
            write_report(directory, report, {})
    except (OSError, ValueError) as error:
        report["error"] = str(error)
        failed = True
    finally:
        write_report(directory, report, env)
    return int(failed)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--suite", choices=("full", "desktop", "rest", "platform"), default="full")
    parser.add_argument("--output", type=Path)
    args = parser.parse_args()
    return run_suite(args.suite, output=args.output)


if __name__ == "__main__":
    sys.exit(main())
