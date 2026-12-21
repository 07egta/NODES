"""Count independent inventory scopes; never infer GH compatibility from registration."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re


STATUSES = {"VERIFIED", "IMPLEMENTED", "PARTIAL", "APPROXIMATE", "MISSING", "BLOCKED", "UNKNOWN"}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def unique(rows, key, label):
    result = {}
    for row in rows:
        identity = key(row)
        require(identity and identity not in result, f"{label}: duplicate or empty ID {identity}")
        result[identity] = row
    return result


def distribution(rows, field):
    counts = Counter(row[field] for row in rows)
    require(set(counts) <= STATUSES, f"Unknown {field}: {set(counts) - STATUSES}")
    return dict(sorted(counts.items()))


def mapping(rows, field, registry):
    mapped = [row[field] for row in rows if row[field] is not None]
    require(all(isinstance(x, str) and x for x in mapped), "Invalid mapped ID")
    present = [x for x in mapped if x in registry]
    return {
        "rows_with_registry_mapping": len(present),
        "distinct_mapped_registry_ids": len(set(present)),
        "dangling_registry_ids": sorted(set(mapped) - registry.keys()),
    }


def summarize(registry, catalog, official, expected_sha=None):
    require(registry["schema_version"] == 2 and catalog["schema_version"] == 1
            and official["schema_version"] == 1, "Unsupported schema")
    revision = registry["source_revision"]
    require(revision is None or (isinstance(revision, str) and re.fullmatch(r"[0-9a-f]{40}", revision)),
            "Invalid registry revision")
    if expected_sha is not None:
        require(re.fullmatch(r"[0-9a-f]{40}", expected_sha) and revision == expected_sha,
                "Registry is not labeled with expected revision")
    rows = registry["nodes"]
    ids = unique(rows, lambda r: r["nodes_id"], "registry")
    require(all(isinstance(i, str) and i for i in ids), "Invalid registry ID")
    registrations = Counter(row["registration"] for row in rows)
    require(set(registrations) <= {"picker", "definition_only"}, "Unknown registration type")
    require(len(ids) == registry["registered_count"] and registrations["picker"] == registry["picker_count"],
            "Registry counts disagree")
    curated = {}
    for family, cases in (("GH1", catalog["components"]), ("GH2", catalog["gh2"]["components"])):
        require(all(r["version_family"] == family for r in cases), f"{family}: wrong family")
        unique(cases, lambda r: (r["category"], r["name"]), family)
        curated[family] = {
            "scope": "curated candidates only; not the complete product inventory",
            "candidate_count": len(cases),
            "catalog_status_claims": distribution(cases, "status"),
            **mapping(cases, "nodes_id", ids),
        }
    require(official["product_family"] == "GH2", "Wrong official family")
    entries = official["entries"]
    public_ids = unique(entries, lambda r: r["public_id"], "GH2 index")
    require(all(re.fullmatch(r"[0-9a-f]{32}", i) for i in public_ids), "Invalid public ID")
    require(len(entries) == official["inventory_count"] == official["source"]["published_entry_count"],
            "Official index counts disagree")
    return {
        "registry_source_revision": revision,
        "registry_revision_provenance": registry.get("source_revision_provenance"),
        "registry_registration_counts": dict(sorted(registrations.items())),
        "registry_distinct_id_count": len(ids),
        "registry_semantic_unique_implemented_count": None,
        "registry_behavior_verified_count": None,
        "catalog_baseline_commit": catalog.get("baseline_commit"),
        "curated": curated,
        "gh2_official_snapshot": {
            "source": official["source"],
            "entry_count_including_parameters": len(entries),
            "implementation_status_claims": distribution(entries, "implementation_status"),
            "compatibility_status_claims": distribution(entries, "compatibility_status"),
            "test_status_claims": dict(sorted(Counter(r["test_status"] for r in entries).items())),
            **mapping(entries, "nodes_node_id", ids),
        },
        "gh1_complete_inventory_count": None,
        "overall_gh_compatibility_rate": None,
        "limitations": [
            "IDs are not semantic implementations; no runtime or oracle verification performed.",
            "Catalog claims refer to their own baseline, not necessarily the registry revision.",
            "GH2 snapshot includes parameters; curated GH1 and GH2 scopes must not be merged.",
            "Use actual capture comparison for numeric agreement; no compatibility rate inferred.",
        ],
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--registry", type=Path, required=True)
    parser.add_argument("--catalog", type=Path, default=Path("docs/compatibility/gh_catalog.json"))
    parser.add_argument("--official", type=Path, default=Path("docs/compatibility/gh2_official_inventory.json"))
    parser.add_argument("--expected-sha")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    paths = {"registry": args.registry, "catalog": args.catalog, "official": args.official}
    raw = {key: path.read_bytes() for key, path in paths.items()}
    result = summarize(*(json.loads(raw[k]) for k in paths), expected_sha=args.expected_sha)
    result["input_sha256"] = {k: hashlib.sha256(v).hexdigest() for k, v in raw.items()}
    with args.output.open("x", encoding="utf-8") as out:
        json.dump(result, out, ensure_ascii=False, indent=2, allow_nan=False)
        out.write("\n")
    scopes = [*result["curated"].values(), result["gh2_official_snapshot"]]
    return int(any(scope["dangling_registry_ids"] for scope in scopes))


if __name__ == "__main__":
    raise SystemExit(main())
