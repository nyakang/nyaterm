#!/usr/bin/env python3
"""Report desktop source trends and declared Cargo edges without building Rust."""

from __future__ import annotations

import json
import re
import subprocess
from collections import Counter, defaultdict
from pathlib import Path

if __package__:
    from .check_architecture import APP_OBSERVER, ROOT
else:
    from check_architecture import APP_OBSERVER, ROOT


def workspace_graph(packages: list[dict]) -> dict:
    """Count package names once across aliases and platform conditions."""
    members = {p["name"] for p in packages}
    edges = {}
    for package in packages:
        deps = {d["name"] for d in package["dependencies"] if d["kind"] != "dev"}
        edges[package["name"]] = {
            "dependencies": len(deps),
            "direct": sorted(deps & members),
            "dev": sorted({d["name"] for d in package["dependencies"]
                           if d["kind"] == "dev"} & members),
        }
    for name, node in edges.items():
        seen = set()
        pending = node["direct"].copy()
        while pending:
            dep = pending.pop()
            if dep not in seen:
                seen.add(dep)
                pending.extend(edges[dep]["direct"])
        if name in seen:
            raise ValueError(f"workspace dependency cycle through {name}")
        node["reachable"] = sorted(seen)
    return edges


# Use rustfmt item indentation so braces inside literals don't end an impl.
TEST_ITEM = re.compile(
    r"^(?P<indent> *)#\[cfg\(test\)\]\n"
    r"(?:(?P=indent)#[^\n]*\n)*(?P=indent)"
    # Multi-line imports close with `};`. Stop at the import's own semicolon
    # before the general block rule can consume a subsequent production item.
    r"(?:(?:pub(?:\([^)]*\))? )?use\s+[^;]+;|[^\n]*?(?:[,;}] *$|\n.*?^(?P=indent)\}$))\n?",
    re.MULTILINE | re.DOTALL,
)
APP_IMPL = re.compile(r"^impl NyaTermApp \{(.*?)^\}", re.MULTILINE | re.DOTALL)
METHOD = re.compile(r"^    (?:pub(?:\([^)]*\))? )?(?:async )?fn \w+", re.MULTILINE)
RENDER = re.compile(r"^impl (?:gpui::)?Render for (\w+Panel)\b", re.MULTILINE)
EMITTER = re.compile(r"^impl (?:gpui::)?EventEmitter<[^>]+> for (\w+Panel)\b", re.MULTILINE)


def production(path: Path, source: str) -> str:
    if ("tests" in path.parts or path.stem in {"tests", "test_support"}
            or any(part.endswith(("_tests", "_test")) for part in path.with_suffix("").parts)):
        return ""
    return TEST_ITEM.sub("", source)


def routes(source: str, handler: str) -> int:
    """Top-level conditional branches and literal match arms in a registry handler."""
    body = source.split(f"fn {handler}(", 1)[1].split("\n    }", 1)[0]
    pattern = r'^        (?:\} else )?if |^            "[^"]+"(?:\n            \| "[^"]+")* =>'
    return len(re.findall(pattern, body, re.M))


def desktop_metrics(root: Path) -> dict:
    modules = defaultdict(Counter)
    renderers, emitters = set(), set()
    for path in sorted(root.rglob("*.rs")):
        rel = path.relative_to(root)
        if rel.parts[0] not in {"src", "tests"}:
            continue
        module = rel.with_suffix("").relative_to("src") if rel.parts[0] == "src" else rel
        key = "/".join(module.parts[:2 if module.parts[0] == "features" else 1])
        source = path.read_text(encoding="utf-8")
        code = production(rel, source)
        lines = len(code.splitlines())
        blocks = APP_IMPL.findall(code)
        counts = modules[key]
        counts.update(
            files=1, production=lines, tests=len(source.splitlines()) - lines,
            app_files=int(bool(re.search(r"\bNyaTermApp\b", code))),
            impl_files=int(bool(blocks)), impl_blocks=len(blocks),
            methods=sum(len(METHOD.findall(b)) for b in blocks),
            observer_files=int(bool(APP_OBSERVER.search(code))),
        )
        renderers.update(RENDER.findall(code))
        emitters.update(EMITTER.findall(code))
        if key in {"features/text_inputs", "features/selects"}:
            field = "text_input" if path.stem == "text_inputs" else "select"
            counts[f"{field}_branches"] = routes(code, f"on_{field}_changed")
    totals = Counter()
    for counts in modules.values():
        totals.update(counts)
    return {"totals": totals, "modules": modules, "event_panels": sorted(renderers & emitters)}


def main() -> None:
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--no-deps"], cwd=ROOT
    )
    graph = workspace_graph(json.loads(metadata)["packages"])
    desktop = desktop_metrics(ROOT / "crates/nyaterm-desktop")
    print(json.dumps({"desktop": desktop, "workspace": graph}, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
