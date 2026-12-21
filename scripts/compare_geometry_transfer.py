#!/usr/bin/env python3
"""Run exact baseline and candidate benchmark binaries in separate Linux processes."""
import argparse
import json
import statistics
import subprocess
import tempfile
from pathlib import Path


def run(executable, case):
    with tempfile.TemporaryDirectory() as temp:
        rss = Path(temp) / "rss"
        result = subprocess.run(
            ["/usr/bin/time", "-f", "%M", "-o", str(rss), str(executable), case, "3"],
            check=True,
            text=True,
            capture_output=True,
        )
        row = json.loads(result.stdout)
        row["peak_rss_kib"] = int(rss.read_text().strip())
        if row["case"] != case or len(row["timings_ms"]) != 3:
            raise ValueError("unexpected benchmark result")
        return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--base-sha", required=True)
    parser.add_argument("--head-sha", required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    executables = {
        "baseline": args.baseline.resolve(),
        "candidate": args.candidate.resolve(),
    }
    report = {"base_sha": args.base_sha, "head_sha": args.head_sha, "cases": {}}
    for case in ("merge-one", "merge-many", "camera"):
        samples = {"baseline": [], "candidate": []}
        for pair in range(5):
            order = ("baseline", "candidate") if pair % 2 == 0 else ("candidate", "baseline")
            for label in order:
                samples[label].append(run(executables[label], case))
        rows = samples["baseline"] + samples["candidate"]
        for key in ("digest", "logical_vertices", "logical_triangles"):
            if len({row[key] for row in rows}) != 1:
                raise ValueError(f"{case}: baseline/candidate {key} mismatch")
        summary = {}
        for label, data in samples.items():
            summary[label] = {
                "median_ms": statistics.median(
                    [ms for row in data for ms in row["timings_ms"]]
                ),
                "median_peak_rss_kib": statistics.median(
                    [row["peak_rss_kib"] for row in data]
                ),
                "unique_mesh_payload_bytes": data[0]["unique_mesh_payload_bytes"],
            }
        report["cases"][case] = {"summary": summary, "samples": samples}
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
