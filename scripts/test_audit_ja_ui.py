"""Regression fixtures for the inlined Japanese labels in the existing Rust UI."""
import importlib.util
import unittest
from pathlib import Path

MODULE = Path(__file__).with_name("audit_ja_ui.py")
spec = importlib.util.spec_from_file_location("audit_ja_ui", MODULE)
assert spec is not None and spec.loader is not None
audit = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audit)


class JapaneseUiFixtureTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.sources = {
            path: (audit.ROOT / path).read_text(encoding="utf-8")
            for path in ("src/command_palette.rs", "src/help.rs", "src/node_shelf.rs")
        }

    def test_actual_resources_pass(self):
        self.assertEqual(audit.check_sources(self.sources), [])

    def test_missing_label_is_detected(self):
        broken = dict(self.sources)
        broken["src/command_palette.rs"] = broken["src/command_palette.rs"].replace(
            '"グリッドスナップを切り替える"', '"snap"'
        )
        self.assertTrue(audit.check_sources(broken))

    def test_missing_placeholder_is_detected(self):
        broken = dict(self.sources)
        broken["src/node_shelf.rs"] = broken["src/node_shelf.rs"].replace(
            "入力: {inputs} → 出力: {}", "入力: {inputs} → 出力:"
        )
        self.assertTrue(any("format template" in e for e in audit.check_sources(broken)))

    def test_technical_term_in_unrelated_help_does_not_mask_error(self):
        broken = dict(self.sources)
        broken["src/help.rs"] = broken["src/help.rs"].replace(
            "データツリー（複数のブランチ）を 1 本のリストにフラット化します。",
            "ツリー（複数の枝）を 1 本のリストにまとめます。",
        ) + '\n// データツリー ブランチ フラット化\n'
        self.assertTrue(any("Flatten" in e for e in audit.check_sources(broken)))

    def test_missing_technical_term_is_detected(self):
        broken = dict(self.sources)
        broken["src/help.rs"] = broken["src/help.rs"].replace("フラット化", "平坦にする")
        self.assertTrue(audit.check_sources(broken))


if __name__ == "__main__":
    unittest.main()
