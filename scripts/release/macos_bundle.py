"""Read the base macOS bundle contract also embedded by nyaterm-core."""

from __future__ import annotations

import json
from pathlib import Path


CONTRACT_PATH = (
    Path(__file__).resolve().parents[2]
    / "crates/nyaterm-core/src/packaging/macos-bundle.json"
)
LAYOUT = json.loads(CONTRACT_PATH.read_text(encoding="utf-8"))
