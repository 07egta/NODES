import copy
import unittest
from quality_coverage_summary import summarize


class SummaryTests(unittest.TestCase):
    def setUp(self):
        self.sha = "a" * 40
        self.registry = {"schema_version": 2, "source_revision": self.sha,
                         "registered_count": 2, "picker_count": 1,
                         "nodes": [{"nodes_id": "a", "registration": "picker"},
                                   {"nodes_id": "cluster", "registration": "definition_only"}]}
        def candidate(family, name, node):
            return {"version_family": family, "category": "Maths", "name": name,
                    "nodes_id": node, "status": "PARTIAL"}
        self.catalog = {"schema_version": 1, "components": [candidate("GH1", "A", "a"),
                                                             candidate("GH1", "B", "a")],
                        "gh2": {"components": [candidate("GH2", "A", "missing")]}}
        self.official = {"schema_version": 1, "product_family": "GH2", "inventory_count": 1,
                         "source": {"published_entry_count": 1}, "entries": [
                             {"public_id": "0" * 32, "implementation_status": "UNKNOWN",
                              "compatibility_status": "UNKNOWN", "test_status": "UNKNOWN",
                              "nodes_node_id": None}]}

    def summarize(self, expected_sha=None):
        return summarize(self.registry, self.catalog, self.official, expected_sha)

    def test_denominators_are_separate_and_aliases_count_once(self):
        result = self.summarize(self.sha)
        self.assertEqual(result["registry_distinct_id_count"], 2)
        self.assertEqual(result["curated"]["GH1"]["rows_with_registry_mapping"], 2)
        self.assertEqual(result["curated"]["GH1"]["distinct_mapped_registry_ids"], 1)
        self.assertEqual(result["curated"]["GH2"]["dangling_registry_ids"], ["missing"])
        self.assertEqual(result["gh2_official_snapshot"]["entry_count_including_parameters"], 1)
        self.assertIsNone(result["overall_gh_compatibility_rate"])
        self.assertIsNone(result["registry_behavior_verified_count"])

    def test_missing_source_is_historical_only(self):
        self.registry["source_revision"] = None
        self.assertIsNone(self.summarize()["registry_source_revision"])
        with self.assertRaises(ValueError):
            self.summarize(self.sha)

    def test_reject_duplicate_and_inconsistent_counts(self):
        original = copy.deepcopy(self.registry)
        self.registry["nodes"][1]["nodes_id"] = "a"
        with self.assertRaises(ValueError):
            self.summarize()
        self.registry = original
        self.official["inventory_count"] = 2
        with self.assertRaises(ValueError):
            self.summarize()

    def test_reject_family_and_status_mismatch(self):
        self.catalog["components"][0]["version_family"] = "GH2"
        with self.assertRaises(ValueError):
            self.summarize()
        self.catalog["components"][0]["version_family"] = "GH1"
        self.catalog["components"][0]["status"] = "COMPATIBLE_BY_NAME"
        with self.assertRaises(ValueError):
            self.summarize()


if __name__ == "__main__":
    unittest.main()
