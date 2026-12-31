"""Interleave two sets of prebuilt terminal probes and summarize per-process timings."""
import argparse
import csv
import json
import subprocess
import sys
from collections import defaultdict
from pathlib import Path
from statistics import median

SCENES = ["history-hot", "occurrences-hot", "text-hot", "text-cold"]
SIDES = ["base", "new"]


def sample(directory, case, index, notes):
    suffix = ".exe" if sys.platform == "win32" else ""
    stem = directory / f"{case}{index}"

    def run(name, *args):
        return subprocess.run(
            [directory / (name + suffix), *map(str, args)],
            capture_output=True, timeout=90, check=True,
        )

    if case == "cpu":
        data = run("terminal_pipeline_probe").stdout
    elif case == "kw":
        data = run("keyword_highlight_probe", 4, 4 * index).stdout
    elif case == "notes" and notes:
        data = run("notes", "background_command_notes_benchmark", "--ignored", "--nocapture").stderr
    else:
        kind, cache = case.split("-")
        data = run("renderer_probe", "cell", kind, cache, 1, stem.with_suffix(".png")).stdout
        stem.with_suffix(".json").write_bytes(data)
        return
    stem.with_suffix(".csv").write_bytes(data)


def measurements(directory, index, notes):
    groups = defaultdict(list)
    work = []
    for kind in ["cpu", "kw"] + (["notes"] if notes else []):
        with (directory / f"{kind}{index}.csv").open(encoding="utf8") as src:
            for row in csv.reader(src):
                if not row or row[0] == "case":
                    continue
                if kind == "kw":
                    work.append(row[:5] + row[6:])
                    groups["/".join(row[:4])].append(int(row[5]) / 1000)
                elif kind == "cpu":
                    groups[row[0]].append(int(row[2]) / 1000)
                elif row[0] == "notes":
                    groups["notes-" + row[1]].append(int(row[3]) / 1000)
    # Also accept archived results from the original ASCII-only probe.
    mixed_cases = 8 if "find-mixed-miss" in groups else 0
    if len(groups) != 11 + mixed_cases + 144 + 3 * notes:
        raise ValueError(f"Incomplete samples in {directory}, round {index}")
    results = {}
    for key, values in groups.items():
        if len(values) != (4 if "/" in key else 11):
            raise ValueError(f"Incomplete samples for {key}")
        results[key] = median(values)
    for case in SCENES:
        stats = json.loads((directory / f"{case}{index}.json").read_bytes())
        for stage in ["prepaint", "paint", "draw", "dirty_to_present", "platform_submit_cpu"]:
            if stage in ("prepaint", "paint", "draw") and stats[stage]["count"] != 240:
                raise ValueError(f"Missing frames in {case}, round {index}")
            for pct in ["p50_us", "p95_us"]:
                results[f"{case.replace('-', '/')}/{stage}/{pct}"] = stats[stage][pct]
    return results, work


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="Parent of base/ and new/ probe directories")
    parser.add_argument("--pairs", type=int, default=6)
    parser.add_argument("--notes", action="store_true", help="Include desktop test executables named notes")
    parser.add_argument("--summarize-only", action="store_true")
    args = parser.parse_args()
    root = args.root.resolve()
    runs = defaultdict(list)
    for index in range(args.pairs):
        if not args.summarize_only:
            for case in ["cpu"] + (["notes"] if args.notes else []) + ["kw", *SCENES]:
                for side in SIDES if index % 2 == 0 else reversed(SIDES):
                    sample(root / side, case, index, args.notes)
        for case in SCENES:
            before, after = [(root / side / f"{case}{index}.png").read_bytes() for side in SIDES]
            if not before or before != after:
                raise ValueError(f"Native readback differs for {case}, round {index}")
        (a, work_a), (b, work_b) = [measurements(root / side, index, args.notes) for side in SIDES]
        if work_a != work_b or a.keys() != b.keys():
            raise ValueError(f"Workload mismatch in round {index}")
        for key in a:
            runs[key].append((a[key], b[key]))

    with (root / "terminal_pipeline_results.csv").open("w", newline="", encoding="utf8") as dst:
        out = csv.writer(dst, lineterminator="\n")
        out.writerow(["case", "base_us", "new_us", "median_paired_change_pct", "faster_pairs",
                      *[f"{side}{i}_us" for i in range(args.pairs) for side in SIDES]])
        for key, pairs in runs.items():
            a, b = zip(*pairs)
            changes = [100 * (y / x - 1) for x, y in pairs if x]
            out.writerow([key, round(median(a), 4), round(median(b), 4),
                          round(median(changes), 2) if changes else "", sum(y < x for x, y in pairs),
                          *[round(v, 4) for pair in pairs for v in pair]])


if __name__ == "__main__":
    main()
