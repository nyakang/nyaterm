"""Regression coverage for rejecting split GPUI runtime dependency graphs."""
import importlib.util
from pathlib import Path
import unittest

_SPEC = importlib.util.spec_from_file_location(
    "check_gpui_dependencies", Path(__file__).parents[1] / "ci" / "check_gpui_dependencies.py"
)
assert _SPEC and _SPEC.loader
CHECK = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(CHECK)


class GpuiDependencyTests(unittest.TestCase):
    def setUp(self):
        self.gpui = "a" * 40
        self.kit = "b" * 40
        self.metadata = {"packages": [
            {"name": name, "source": f"git+https://github.com/nyakang/{repo}?rev={rev}#{rev}"}
            for name, repo, rev in [
                ("gpui", "gpui", self.gpui), ("gpui_platform", "gpui", self.gpui),
                ("gpui-macros", "gpui", self.gpui), ("gpui_sum_tree", "gpui", self.gpui),
                ("gpui-base", "gpui-kit", self.kit), ("gpui-kit", "gpui-kit", self.kit),
            ]
        ]}

    def errors(self):
        return CHECK.problems(self.metadata, self.gpui, self.kit)

    def test_coherent_published_families_pass(self):
        self.assertEqual(self.errors(), [])

    def test_abbreviated_manifest_revisions_accept_full_resolved_commits(self):
        for package in self.metadata["packages"]:
            source, commit = package["source"].split("#")
            package["source"] = source.replace(commit, commit[:8]) + "#" + commit
        self.assertEqual(CHECK.problems(self.metadata, self.gpui[:8], self.kit[:8]), [])

    def test_abbreviated_revision_cannot_hide_split_resolved_commits(self):
        for package in self.metadata["packages"]:
            source, commit = package["source"].split("#")
            package["source"] = source.replace(commit, commit[:8]) + "#" + commit
        package = self.metadata["packages"][2]
        package["source"] = package["source"].split("#")[0] + "#" + self.gpui[:8] + "c" * 32
        errors = CHECK.problems(self.metadata, self.gpui[:8], self.kit[:8])
        self.assertTrue(any("gpui resolves to multiple commits" in error for error in errors))

    def test_resolved_commit_must_be_a_full_hex_hash(self):
        source = self.metadata["packages"][0]["source"].split("#")[0]
        for commit in [self.gpui[:8], self.gpui + "a", self.gpui[:8] + "z" * 32, ""]:
            with self.subTest(commit=commit):
                self.metadata["packages"][0]["source"] = source + "#" + commit
                self.assertTrue(self.errors())

    def test_registry_runtime_next_to_fork_is_rejected(self):
        self.metadata["packages"].append({"name": "gpui", "source": "registry+https://github.com/rust-lang/crates.io-index"})
        self.assertTrue(any("found 2" in e for e in self.errors()))

    def test_snapshot_runtime_is_rejected(self):
        self.metadata["packages"].append({"name": "gpui-pre", "source": "registry+https://github.com/rust-lang/crates.io-index"})
        self.assertTrue(self.errors())

    def test_path_override_is_rejected(self):
        self.metadata["packages"][0]["source"] = None
        self.assertTrue(any("path dependency" in e for e in self.errors()))

    def test_different_macro_revision_is_rejected(self):
        self.metadata["packages"][2]["source"] = self.metadata["packages"][2]["source"].replace(self.gpui, "c" * 40)
        self.assertTrue(any("gpui-macros" in e for e in self.errors()))

    def test_inactive_optional_runtime_is_not_part_of_application_graph(self):
        for package in self.metadata["packages"]:
            package["version"] = "0.3.0"
        tree = "\n".join(p["name"] + " v0.3.0" for p in self.metadata["packages"])
        self.metadata["packages"].append({
            "name": "gpui-fast", "version": "0.1.22", "source": "registry+crates.io"
        })
        active = CHECK.active_metadata(self.metadata, tree)
        self.assertEqual(CHECK.problems(active, self.gpui, self.kit), [])
        active = CHECK.active_metadata(self.metadata, tree + "\ngpui-fast v0.1.22")
        self.assertTrue(any("gpui-fast" in e for e in CHECK.problems(active, self.gpui, self.kit)))

    def test_selected_same_version_from_two_sources_is_rejected(self):
        for package in self.metadata["packages"]:
            package["version"] = "0.3.0"
        tree = "\n".join(p["name"] + " v0.3.0" for p in self.metadata["packages"])
        self.metadata["packages"].append({
            "name": "gpui", "version": "0.3.0", "source": "registry+crates.io"
        })
        active = CHECK.active_metadata(self.metadata, tree)
        self.assertTrue(any("found 2" in e for e in CHECK.problems(active, self.gpui, self.kit)))


if __name__ == "__main__":
    unittest.main()
