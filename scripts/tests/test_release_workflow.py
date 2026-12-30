"""Exercise release job gates without dispatching any publishing operation."""

from __future__ import annotations

import re
import unittest
from pathlib import Path


WORKFLOW = Path(__file__).resolve().parents[2] / ".github/workflows/release.yml"


def jobs() -> dict[str, str]:
    parts = re.split(r"^  ([a-z_][a-z_0-9]*):\s*$", WORKFLOW.read_text(encoding="utf-8"), flags=re.M)
    return dict(zip(parts[1::2], parts[2::2]))


def gate(job: str, values: dict[str, object]) -> bool:
    condition = re.search(r"^    if: (.+(?:\n      [^\n]+)*)", job, flags=re.M).group(1)
    condition = condition.removeprefix(">-").strip().replace("\n", " ")
    condition = condition.replace("always()", "True")
    for name, value in sorted(values.items(), key=lambda item: -len(item[0])):
        condition = condition.replace(name, repr(value))
    condition = re.sub(r"\btrue\b(?=(?:[^']*'[^']*')*[^']*$)", "True", condition)
    condition = condition.replace("&&", " and ").replace("||", " or ")
    # Only literals/boolean operators remain; never evaluate shell or workflow code.
    if re.search(r"[^\w\s'().=!-]", condition):
        raise ValueError(f"unexpected gate expression: {condition}")
    return bool(eval(condition, {"__builtins__": {}}, {}))


class ReleaseWorkflowTests(unittest.TestCase):
    def test_release_does_not_run_rust_tests(self):
        blocks = jobs()
        self.assertNotIn("test", blocks)
        self.assertNotIn("rust-tests.yml", WORKFLOW.read_text(encoding="utf-8"))
        self.assertNotIn("resolve_test_run.py", WORKFLOW.read_text(encoding="utf-8"))
        values = {
            "needs.preflight.result": "success",
            "needs.preflight.outputs.publish": "true",
            "inputs.source_run_id": "",
            "needs.package.result": "success",
            "needs.focal.result": "success",
            "inputs.verify_release": False,
        }
        self.assertTrue(gate(blocks["package"], values))
        self.assertTrue(gate(blocks["focal"], values))
        self.assertTrue(gate(blocks["prepare_release"], values))

    def test_macos_x64_uses_arm64_cross_build_and_rosetta_validation_by_default(self):
        package = WORKFLOW.with_name("native-package.yml").read_text(encoding="utf-8")
        release = WORKFLOW.read_text(encoding="utf-8")
        self.assertIn("macos_x64_runner", package)
        self.assertIn('"macos-x64":"macos-15"', package.replace(" ", ""))
        self.assertNotIn("matrix.label == 'macos-arm64' && inputs.macos_x64_runner == 'intel'", package)
        self.assertIn("TARGET == 'x86_64-apple-darwin'", package)
        self.assertIn("arch -x86_64", package)
        self.assertIn("test_macos_bundle.py", package)
        self.assertIn("NYATERM_CARGO_TIMINGS", package)
        # Tag pushes leave `inputs` empty; boolean reusable-workflow inputs must
        # evaluate to an explicit boolean rather than null/empty string.
        self.assertIn("cargo_timings: ${{ inputs.cargo_timings == true }}", release)

    def test_release_packaging_avoids_global_two_job_throttle_and_accelerates_windows_and_focal(self):
        package = WORKFLOW.with_name("native-package.yml").read_text(encoding="utf-8")
        focal = WORKFLOW.with_name("linux-focal.yml").read_text(encoding="utf-8")
        self.assertNotIn("CARGO_BUILD_JOBS: '2'", package)
        self.assertNotIn("CARGO_BUILD_JOBS=2", focal)
        self.assertNotIn("CARGO_PROFILE_RELEASE_PACKAGE_NYATERM_DESKTOP_CODEGEN_UNITS", package)
        self.assertRegex(package, r"if \(\$env:TARGET -eq 'aarch64-pc-windows-msvc'\) \{\s+\$env:CARGO_BUILD_JOBS = '2'")
        self.assertIn("Add-MpPreference -ExclusionPath", package)
        self.assertIn("CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER=lld-link", package)
        self.assertIn("CARGO_TARGET_AARCH64_PC_WINDOWS_MSVC_LINKER=lld-link", package)
        self.assertIn("bash scripts/ci/cargo-cache.sh configure-focal", focal)
        self.assertIn("NYATERM_FOCAL_CACHE_ROOT:/cache/focal", focal)
        self.assertIn("actions/cache@v4", focal)

    def test_packaged_macos_archive_runs_the_updater_validation(self) -> None:
        package = WORKFLOW.with_name("native-package.yml").read_text(encoding="utf-8")
        validation = re.search(
            r"      - name: Test macOS updater against packaged archive\n(.*?)(?=      - name:)",
            package, re.S,
        ).group(1)
        self.assertIn("if: runner.os == 'macOS'", validation)
        self.assertIn('export NYATERM_TEST_MACOS_ARCHIVE=', validation)
        self.assertIn('NyaTerm_${ARTIFACT_VERSION}_macos_${arch}.app.tar.gz', validation)
        self.assertIn(
            "cargo test -p nyaterm-updater --lib --locked macos_release_archive_validation -- --ignored",
            validation,
        )

    def test_packaged_portable_zip_runs_the_updater_round_trip_test(self) -> None:
        package = WORKFLOW.with_name("native-package.yml").read_text(encoding="utf-8")
        validation = re.search(
            r"      - name: Test portable updater against packaged ZIP\n(.*?)(?=      - name:)",
            package, re.S,
        ).group(1)
        self.assertIn("if: runner.os == 'Windows'", validation)
        self.assertIn("NYATERM_TEST_PORTABLE_ARCHIVE = (Resolve-Path", validation)
        self.assertIn("NYATERM_TEST_PORTABLE_ARCH =", validation)
        self.assertIn(
            "cargo test -p nyaterm-updater --lib --locked portable_release_archive_round_trip -- --ignored",
            validation,
        )

    def test_windows_packaging_preserves_msvc_path_in_release_and_snapshot(self) -> None:
        for workflow in (WORKFLOW.with_name("native-package.yml"),):
            with self.subTest(workflow=workflow.name):
                content = workflow.read_text(encoding="utf-8")
                linux_macos = re.search(
                    r"      - name: Package native application\n(.*?)(?=      - name:)",
                    content, re.S,
                ).group(1)
                windows = re.search(
                    r"      - name: Package native application \(Windows MSVC\)\n(.*?)(?=      - name:)",
                    content, re.S,
                ).group(1)
                self.assertIn("if: runner.os != 'Windows'", linux_macos)
                self.assertIn("shell: bash", linux_macos)
                self.assertIn("if: runner.os == 'Windows'", windows)
                self.assertIn("shell: pwsh", windows)
                self.assertIn("Get-Command link.exe -CommandType Application", windows)
                self.assertIn("Select-Object -First 1).Source", windows)
                self.assertNotIn("Application -ErrorAction Stop).Source", windows)
                self.assertIn(r"\\VC\\Tools\\MSVC", windows)
                linker_pattern = re.search(
                    r"if \(\$linker -notmatch '([^']+)'\)", windows
                ).group(1)
                for arch in ("x64", "arm64"):
                    with self.subTest(arch=arch):
                        msvc = rf"C:\Program Files\Microsoft Visual Studio\18\Enterprise\VC\Tools\MSVC\14.51.36231\bin\HostX64\{arch}\link.exe"
                        self.assertRegex(msvc, re.compile(linker_pattern, re.I))
                self.assertIsNone(re.search(linker_pattern, r"C:\Program Files\Git\usr\bin\link.exe", re.I))
                self.assertIn('python scripts/release/package_native.py "$env:TARGET"', windows)
                self.assertIn("if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }", windows)

    def test_stable_windows_packages_install_pinned_wix_and_sign_msi(self) -> None:
        package = WORKFLOW.with_name("native-package.yml").read_text(encoding="utf-8")
        install = re.search(r"      - name: Install WiX\n(.*?)(?=      - name:)", package, re.S).group(1)
        self.assertIn("runner.os == 'Windows' && inputs.release_type == 'release' && !contains(inputs.version, '-')", install)
        self.assertIn("./scripts/ci/install-wix.ps1", install)
        preparation = jobs()["prepare_release"]
        self.assertIn('if [[ "${PRERELEASE}" == \'false\' ]]; then', preparation)
        for architecture in ("x64", "arm64"):
            self.assertIn(f'"dist-release/NyaTerm_${{VERSION}}_windows_{architecture}.msi"', preparation)
        self.assertIn('".msi": "application/x-msi"', (WORKFLOW.parents[2] / "scripts/release/release_io.py").read_text(encoding="utf-8"))
        installer = WORKFLOW.parents[2] / "scripts/ci/install-wix.ps1"
        self.assertIn("$version = '6.0.2'", installer.read_text(encoding="utf-8"))
        snapshot = WORKFLOW.with_name("main-snapshot.yml").read_text(encoding="utf-8")
        self.assertNotIn("install-wix", snapshot)

    def test_rehearsal_never_enables_publication(self) -> None:
        blocks = jobs()
        for publish, verify, package, reuse, expected in (
            (False, False, "success", "", False),
            (False, True, "success", "", True),
            (False, True, "skipped", "123", True),
            (False, True, "failure", "", False),
            (True, False, "success", "", True),
        ):
            with self.subTest(publish=publish, verify=verify, package=package):
                values = {
                    "needs.preflight.result": "success",
                    "needs.preflight.outputs.publish": str(publish).lower(),
                    "needs.preflight.outputs.native": "",
                    "needs.preflight.outputs.focal": "",
                    "inputs.verify_release": verify,
                    "needs.package.result": package,
                    "needs.focal.result": package,
                    "inputs.source_run_id": reuse,
                    "needs.release.result": "success",
                    "needs.prepare_release.result": "success",
                }
                self.assertEqual(gate(blocks["prepare_release"], values), expected)
                self.assertEqual(gate(blocks["release"], values), publish)
                self.assertEqual(gate(blocks["r2"], values), publish)

    def test_package_and_focal_only_depend_on_preflight_for_new_candidates(self):
        blocks = jobs()
        for job in ("package", "focal"):
            self.assertIn("needs: preflight", blocks[job])
        values = {
            "needs.preflight.result": "success",
            "needs.preflight.outputs.publish": "true",
            "inputs.verify_release": False,
            "inputs.source_run_id": "",
            "needs.package.result": "success",
            "needs.focal.result": "success",
        }
        self.assertTrue(gate(blocks["prepare_release"], values))
        snapshot = WORKFLOW.with_name("main-snapshot.yml").read_text()
        self.assertIn("uses: ./.github/workflows/rust-tests.yml", snapshot)
        self.assertIn("needs: [prepare, test]", snapshot)

    def test_manual_rehearsal_routes_every_linux_stage_to_the_selected_runners(self):
        blocks = jobs()
        for name in ("preflight", "package", "focal"):
            self.assertIn("inputs.self_hosted_linux", blocks[name])
        shared = WORKFLOW.with_name("rust-tests.yml").read_text()
        self.assertIn("inputs.self_hosted_linux && matrix.label == 'linux-x64'", shared)
        self.assertIn("inputs.self_hosted_linux && matrix.label == 'linux-desktop'", shared)
        self.assertIn("ubuntu-22.04", shared)
        self.assertIn("if: always()", shared)
        self.assertIn("artifacts/rust-tests/", shared)

    def test_focal_installs_buildkit_capable_client_for_sudo_docker(self):
        focal = WORKFLOW.with_name("linux-focal.yml").read_text()
        self.assertLess(focal.index("bash scripts/ci/install-docker-buildx.sh"),
                        focal.index("sudo -n docker buildx build"))
        self.assertIn("--builder default --load", focal)
        self.assertNotIn("sudo -n docker build --", focal)
        installer = (WORKFLOW.parents[2] / "scripts/ci/install-docker-buildx.sh").read_text()
        self.assertIn("sha256sum --check --strict", installer)
        self.assertIn("/usr/local/lib/docker/cli-plugins/docker-buildx", installer)

    def test_focal_builds_and_signs_both_native_architectures(self):
        focal = WORKFLOW.with_name("linux-focal.yml").read_text()
        self.assertIn("matrix.arch == 'arm64' && 'aarch64-unknown-linux-gnu' || 'x86_64-unknown-linux-gnu'", focal)
        self.assertIn("ubuntu-24.04-arm", focal)
        self.assertIn('"ARM64", "nyaterm-arm64"', focal)
        self.assertIn('--target "$TARGET" --variant glibc231', focal)
        for prefix in ("NyaTerm-linux-", "provenance-linux-"):
            self.assertIn(prefix + "${{ matrix.arch }}-glibc231", focal)
        for arch in ("x64", "arm64"):
            self.assertIn('"dist-release/NyaTerm_${VERSION}_linux_' + arch + '_glibc231.deb"', jobs()["prepare_release"])

    def test_signing_job_has_no_publication_commands(self) -> None:
        preparation = jobs()["prepare_release"]
        for forbidden in ("gh release create", "gh release upload", "gh release edit", "aws s3", "git push", "gh workflow run"):
            self.assertNotIn(forbidden, preparation)
        self.assertIn("needs: [preflight, prepare_release]", jobs()["release"])

    def test_decoded_signing_key_is_not_persisted_in_step_environment(self) -> None:
        preparation = jobs()["prepare_release"]
        self.assertNotIn('>> "${GITHUB_ENV}"', preparation)
        self.assertIn("unset TAURI_SIGNING_PRIVATE_KEY", preparation)

    def test_later_checkouts_cannot_follow_a_moving_branch(self) -> None:
        blocks = jobs()
        for name in ("prepare_release", "release", "r2", "publish"):
            self.assertIn("ref: ${{ needs.preflight.outputs.source_sha }}", blocks[name])
        self.assertIn("source_sha: ${{ needs.preflight.outputs.source_sha }}", blocks["package"])
        self.assertIn("source_ref: ${{ needs.preflight.outputs.source_sha }}", blocks["focal"])
        self.assertIn("uses: ./.github/workflows/native-package.yml", blocks["package"])
        snapshot = WORKFLOW.with_name("main-snapshot.yml").read_text(encoding="utf-8")
        self.assertIn("uses: ./.github/workflows/native-package.yml", snapshot)
        self.assertIn("cancel-in-progress: false", snapshot)

    def test_downstream_channels_use_the_shared_published_release_resolver(self) -> None:
        publication = jobs()["publish"]
        self.assertLess(publication.index("release_channel.py commit"), publication.index("release_receipt.py create"))
        self.assertLess(publication.index("release_receipt.py create"), publication.index("name: published-release"))
        self.assertIn("name: published-release-tag", publication)
        for filename, channel in (("homebrew", "homebrew"), ("aur", "aur"), ("gitee-release", "gitee"), ("nix", "nix")):
            workflow = WORKFLOW.with_name(f"publish-{filename}.yml").read_text(encoding="utf-8")
            self.assertIn(f"release_receipt.py resolve --channel {channel}", workflow)
            self.assertIn("ref: ${{ github.workflow_sha }}", workflow)
            self.assertNotIn("Publish Cloudflare R2 mirror", workflow)
        gitee = WORKFLOW.with_name("publish-gitee-release.yml").read_text(encoding="utf-8")
        self.assertIn("github.event_name != 'workflow_dispatch' || inputs.upload_small_assets", gitee)

    def test_publication_lock_covers_channel_commit_and_receipt(self) -> None:
        publication = jobs()["publish"]
        self.assertIn("group: release-channel-", publication)
        self.assertIn("cancel-in-progress: false", publication)
        self.assertLess(publication.index("Retain preimage before"), publication.index("release_channel.py commit"))
        self.assertIn("if: always()", publication)
        # Parallel builds, including manual runs from main, must not cancel one another.
        self.assertNotRegex(WORKFLOW.read_text(encoding="utf-8"), r"(?m)^concurrency:")
        self.assertNotIn("cancel-in-progress: true", WORKFLOW.with_name("linux-focal.yml").read_text(encoding="utf-8"))

    def test_recovery_can_verify_a_candidate_from_an_interrupted_publication(self) -> None:
        preflight = jobs()["preflight"]
        self.assertIn('"${RUNNER_TEMP}/release_recovery.py" resolve', preflight)
        preparation = jobs()["prepare_release"]
        self.assertIn("name: release-candidate", preparation)
        self.assertIn("scripts/release/verify_candidate.py", preparation)

    def test_raw_recovery_runs_validation_signing_and_metadata_without_rebuilding(self):
        blocks = jobs()
        preparation = blocks["prepare_release"]
        for name in ("Download and verify raw recovery archives", "Download reused signed candidate",
                     "Verify reused signed candidate", "Validate release assets", "Prepare release notes",
                     "Sign and verify legacy updater artifacts", "Generate checksums and manifests"):
            step = re.search(r"      - name: " + re.escape(name) + r"\n(.*?)(?=      - name:)",
                             preparation, re.S).group(1)
            for mode in ("", "raw", "repair", "signed"):
                expected = ((mode in ("raw", "repair")) if name == "Download and verify raw recovery archives" else
                            (mode == "signed") if "reused signed candidate" in name else mode != "signed")
                condition = re.search(r"^        if: (.+)$", step, re.M).group(1)
                self.assertEqual(gate(f"    if: {condition}",
                                      {"needs.preflight.outputs.recovery_mode": mode}), expected)
        self.assertLess(preparation.index("Verify package provenance"),
                        preparation.index("Sign and verify legacy updater artifacts"))
        self.assertIn("SOURCE_RUN_ID: ${{ inputs.source_run_id || github.run_id }}", preparation)

    def test_only_missing_groups_build_and_each_must_succeed_before_signing(self):
        blocks = jobs()
        for native, focal in (("", ""), ("mac", ""), ("", "arm"), ("mac", "arm")):
            values = {
                "needs.preflight.result": "success",
                "inputs.source_run_id": "123", "inputs.verify_release": True,
                "needs.preflight.outputs.publish": "false",
                "needs.preflight.outputs.native": native, "needs.preflight.outputs.focal": focal,
                "needs.package.result": "success" if native else "skipped",
                "needs.focal.result": "success" if focal else "skipped",
            }
            self.assertTrue(gate(blocks["prepare_release"], values))
            for group, requested in (("package", native), ("focal", focal)):
                self.assertEqual(gate(blocks[group], values), bool(requested))
                for bad in ("failure", "cancelled", "skipped" if requested else "success"):
                    self.assertFalse(gate(blocks["prepare_release"], values | {f"needs.{group}.result": bad}))
                for result in ("failure", "cancelled", "skipped", "success"):
                    normal = values | {"inputs.source_run_id": "",
                                       "needs.preflight.outputs.native": "", "needs.preflight.outputs.focal": ""}
                    self.assertTrue(gate(blocks[group], normal))

    def test_recovery_helper_uses_workflow_revision_outside_frozen_source_tree(self):
        blocks = jobs()
        for name in ("preflight", "prepare_release"):
            self.assertIn("WORKFLOW_SHA: ${{ github.workflow_sha }}", blocks[name])
            self.assertIn('git show "${WORKFLOW_SHA}:scripts/release/release_recovery.py" > "${RUNNER_TEMP}/release_recovery.py"',
                          blocks[name])
        self.assertIn("recovery_mode: ${{ steps.source.outputs.recovery_mode }}", blocks["preflight"])

    def test_draft_notes_are_preserved_until_publish_gate(self) -> None:
        blocks = jobs()
        # A GITHUB_TOKEN with contents:read cannot see unpublished draft releases.
        for name in ("preflight", "prepare_release", "release", "publish"):
            self.assertIn("contents: write", blocks[name])
        self.assertIn("Wait for populated draft release", blocks["preflight"])
        self.assertIn("gh release view", blocks["prepare_release"])
        self.assertIn("--json body --jq '.body'", blocks["prepare_release"])
        self.assertNotIn("gh release create", blocks["release"])
        self.assertNotIn("body=@release-notes.md", blocks["release"])
        self.assertNotIn("--draft=false", blocks["release"])
        self.assertIn("release_channel.py commit", blocks["publish"])
        values = {
            "needs.preflight.result": "success",
            "needs.preflight.outputs.publish": "true",
            "needs.release.result": "success",
            "needs.r2.result": "success",
        }
        self.assertTrue(gate(blocks["publish"], values))
        values["needs.r2.result"] = "failure"
        self.assertFalse(gate(blocks["publish"], values))

    def test_recovery_lints_triggering_workflow_not_frozen_checkout(self) -> None:
        preflight = jobs()["preflight"]
        self.assertIn('for _ in {1..36}; do', preflight)
        self.assertIn('git show "${GITHUB_SHA}:.github/workflows/release.yml"', preflight)
        self.assertIn("docker run --rm", preflight)

    def test_auto_discovered_historical_compatibility_fixtures_have_git_history(self) -> None:
        for filename, job_name in (("rust.yml", "python"), ("release.yml", "preflight"), ("main-snapshot.yml", "prepare")):
            content = WORKFLOW.with_name(filename).read_text(encoding="utf-8")
            checkout = content.split(f"\n  {job_name}:\n", 1)[1].split("      - name: Install Python", 1)[0]
            with self.subTest(workflow=filename):
                self.assertIn("fetch-depth: 0", checkout)

if __name__ == "__main__":
    unittest.main()
