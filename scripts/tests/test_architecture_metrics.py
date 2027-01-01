"""Regression fixtures for desktop trend estimates and Cargo graph traversal."""

from pathlib import Path
import unittest

from scripts.ci.architecture_metrics import production, routes, workspace_graph


class MetricTests(unittest.TestCase):
    def test_inline_tests_do_not_hide_production_fields_or_following_items(self):
        source = """struct Panel {
    #[cfg(test)]
    renders: usize,
    active: bool,
}
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests {
    fn check() {}
}
impl Render for Panel {
    fn render() {
    }
}
"""
        self.assertEqual(production(Path("src/panel.rs"), source),
                         "struct Panel {\n    active: bool,\n}\nimpl Render for Panel {\n    fn render() {\n    }\n}\n")
        for name in ("tests/ui.rs", "src/panel_tests.rs", "src/tests/panel.rs"):
            self.assertEqual(production(Path(name), source), "")

    def test_multiline_test_imports_end_before_the_next_item(self):
        retained = "impl NyaTermApp {\n    fn production() {}\n}\n"
        for visibility in ("", "pub ", "pub(crate) "):
            source = (
                "#[cfg(test)]\n#[allow(unused_imports)]\n"
                + visibility + "use super::{\n    A, inner::{B, C},\n};\n"
                + retained
            )
            with self.subTest(visibility=visibility):
                self.assertEqual(production(Path("src/editor.rs"), source), retained)

    def test_registry_counts_joint_arms_once_and_ignores_nested_matches(self):
        self.assertEqual(routes("""    fn change(id: &str) {
        if id == "special" {
            return;
        }
        match id {
            "x"
            | "y" => match value {
                "ignored" => (),
            },
            "z" => (),
        }
    }""", "change"), 3)

    def test_shared_transitive_edges_and_dev_cycles(self):
        def package(name, *deps, dev=()):
            return {"name": name, "dependencies": [
                *({"name": dep, "kind": None} for dep in deps),
                *({"name": dep, "kind": "dev"} for dep in dev),
            ]}

        packages = [package("a", "b", "c", "c", "external"), package("b", "c"),
                    package("c", "d"), package("d", dev=["a"])]
        graph = workspace_graph(packages)
        self.assertEqual(graph["a"]["dependencies"], 3)
        self.assertEqual(graph["a"]["direct"], ["b", "c"])
        self.assertEqual(graph["a"]["reachable"], ["b", "c", "d"])
        self.assertEqual(graph["d"]["dev"], ["a"])
        with self.assertRaisesRegex(ValueError, "cycle"):
            workspace_graph([package("a", "b"), package("b", "a")])
