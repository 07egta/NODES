#!/usr/bin/env python3
"""Static regression checks for Japanese UI copy, without changing i18n runtime."""
from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

def check_sources(sources: dict[str, str]) -> list[str]:
    problems: list[str] = []
    palette = sources["src/command_palette.rs"]
    help_text = sources["src/help.rs"]
    shelf = sources["src/node_shelf.rs"]

    # These are presentation labels, NOT stable command IDs or search aliases.
    expected = {
        "view.canvas_grid": "キャンバスのグリッドを切り替える",
        "view.wireframe": "ワイヤーフレーム表示を切り替える",
        "view.snap": "グリッドスナップを切り替える",
        "view.fit_selection": "選択範囲を表示",
    }
    for command_id, label in expected.items():
        pattern = rf'command\(\s*"{re.escape(command_id)}",\s*"{re.escape(label)}"'
        if not re.search(pattern, palette):
            problems.append(f"missing or nonstandard Japanese label: {command_id}")

    # Allow familiar technical loanwords, preserve the Grasshopper vocabulary.
    for node, phrases in {
        "MeshExactContactPairs": ("許容差", "ブーリアン演算"),
        "Flatten": ("データツリー", "ブランチ", "フラット化"),
        "Graft": ("ブランチ", "グラフト"),
    }.items():
        match = re.search(
            rf"NodeKind::{node},\\s*\\n\\s*\\\"([^\\\"]*)\\\"", help_text
        )
        if not match:
            problems.append(f"missing node-specific help: {node}")
            continue
        for phrase in phrases:
            if phrase not in match.group(1):
                problems.append(f"missing CAD/Grasshopper term in {node}: {phrase}")

    # No free-standing locale dictionaries exist at this SHA; relevant labels are
    # currently inline in Rust. Track that fact instead of pretending to audit
    # non-existent JSON catalogs.
    for phrase in ("配列・模様", "数値・データ", "計測・検査"):
        if f'"{phrase}"' not in shelf:
            problems.append(f"missing node shelf category: {phrase}")

    # Compare literal format placeholders in the immediately adjacent source
    # templates; braces escaped as {{ and }} are not substitution arguments.
    format_literals = [
        ("src/command_palette.rs", '{} 件 · ↑↓ で選択 / Enter で実行 / Esc で閉じる', 1),
        ("src/node_shelf.rs", '入力: {inputs} → 出力: {}', 2),
    ]
    for file_name, value, expected_count in format_literals:
        if value not in sources[file_name]:
            problems.append(f"missing format template: {file_name}: {value}")
            continue
        clean = value.replace("{{", "").replace("}}", "")
        placeholders = re.findall(r"\{(?:[A-Za-z_][A-Za-z_0-9]*|)\}", clean)
        if len(placeholders) != expected_count:
            problems.append(f"placeholder mismatch: {file_name}: {placeholders}")

    # Ensure legacy UI-only labels do not reappear. Existing identifiers and
    # search aliases must remain untouched.
    # Ensure this audit doesn't promote English-only visual terminology.
    for legacy in ('"ワイヤー表示を切り替える"', '"格子に吸着を切り替える"'):
        if legacy in palette:
            problems.append(f"legacy inconsistent label: {legacy}")
    return problems

def main() -> int:
    paths = ("src/command_palette.rs", "src/help.rs", "src/node_shelf.rs")
    sources = {path: (ROOT / path).read_text(encoding="utf-8") for path in paths}
    problems = check_sources(sources)
    if problems:
        for problem in problems:
            print(f"FAIL: {problem}", file=sys.stderr)
        return 1
    print(f"OK: Japanese terminology and placeholder fixtures ({len(paths)} Rust sources)")
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
