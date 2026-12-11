//! Read-only shortcut help assembled from the existing command registry and
//! documented canvas gestures. The keyboard router and key assignments live elsewhere.
use crate::{
    command_palette::{self, AppCommandContext},
    ui_polish,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutHelpRow {
    pub id: String,
    pub keys: String,
    pub label_ja: String,
    pub keywords_en: String,
    pub duplicate: bool,
    pub assigned: bool,
}

fn canonical_key(keys: &str) -> String {
    keys.trim().to_ascii_lowercase().replace(' ', "")
}

/// Windows labels are intentionally displayed as Ctrl, never the macOS Command glyph.
pub fn rows() -> Vec<ShortcutHelpRow> {
    let mut result: Vec<_> = command_palette::commands(&AppCommandContext::default())
        .into_iter()
        .map(|item| ShortcutHelpRow {
            id: item.id.to_string(),
            keys: item.shortcut.unwrap_or("未割当").to_string(),
            label_ja: item.label_ja.to_string(),
            keywords_en: item.keywords_en.to_string(),
            duplicate: false,
            assigned: item.shortcut.is_some(),
        })
        .collect();

    // Non-command canvas bindings and gestures have historically been documented
    // by this table. Keep them visible without writing another key registry.
    // Composite gesture descriptions are displayed verbatim, not rebound.
    for (index, (keys, description)) in ui_polish::SHORTCUTS.iter().enumerate() {
        // Command aliases such as Delete / Backspace and F / Home represent
        // one action; avoid duplicating them as additional gesture rows.
        let covered_by_command = match *keys {
            "Ctrl+Z / Ctrl+Y" | "Delete / Backspace" | "F / Home" => true,
            _ => false,
        };
        if covered_by_command {
            continue;
        }
        if *keys == "?" {
            // The active keyboard handler opens node search, not this dialog.
            result.push(ShortcutHelpRow {
                id: format!("gesture.{index}"),
                keys: (*keys).into(),
                label_ja: "ノードを検索して追加".into(),
                keywords_en: "node search question mark".into(),
                duplicate: false,
                assigned: true,
            });
            continue;
        }
        let already = result.iter().any(|row| row.assigned && row.keys == *keys);
        if already {
            continue;
        }
        result.push(ShortcutHelpRow {
            id: format!("gesture.{index}"),
            keys: (*keys).into(),
            label_ja: (*description).into(),
            keywords_en: String::new(),
            duplicate: false,
            assigned: true,
        });
    }
    // The command palette lists '?' for opening shortcut help, but the keyboard
    // handler opens node search. Do not misrepresent it as a working help binding.
    if let Some(row) = result.iter_mut().find(|row| row.id == "help.shortcuts") {
        row.keys = "未割当".into();
        row.assigned = false;
    }
    let mut counts = BTreeMap::<String, usize>::new();
    for row in result.iter().filter(|row| row.assigned) {
        // Composite gesture descriptions ("A / B") are not identical chords.
        if !row.keys.contains(" / ") && !row.keys.contains(" / Ctrl+") {
            *counts.entry(canonical_key(&row.keys)).or_default() += 1;
        }
    }
    for row in &mut result {
        row.duplicate = row.assigned
            && !row.keys.contains(" / ")
            && counts.get(&canonical_key(&row.keys)).copied().unwrap_or(0) > 1;
    }
    result
}

/// All search terms are normalized with the existing Japanese/ASCII normalizer.
pub fn search<'a>(rows: &'a [ShortcutHelpRow], query: &str) -> Vec<&'a ShortcutHelpRow> {
    let query = ui_polish::normalize(query);
    let words: Vec<_> = query.split_whitespace().collect();
    rows.iter()
        .filter(|row| {
            let haystack = ui_polish::normalize(&format!(
                "{} {} {} {}",
                row.keys, row.label_ja, row.keywords_en, row.id
            ));
            words.iter().all(|word| haystack.contains(word))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_shortcuts_and_unassigned_actions_are_preserved() {
        let entries = rows();
        for command in command_palette::commands(&AppCommandContext::default()) {
            let entry = entries.iter().find(|row| row.id == command.id).unwrap();
            if command.id == "help.shortcuts" {
                assert!(!entry.assigned, "the '?' router opens node search");
            } else {
                assert_eq!(entry.keys, command.shortcut.unwrap_or("未割当"));
                assert_eq!(entry.assigned, command.shortcut.is_some());
            }
            assert_eq!(entry.label_ja, command.label_ja);
        }
        assert!(entries.iter().any(|row| !row.assigned));
    }

    #[test]
    fn japanese_english_windows_and_duplicates() {
        let entries = rows();
        assert!(
            search(&entries, "保存 ctrl+s")
                .iter()
                .any(|row| row.id == "project.save")
        );
        assert!(
            search(&entries, "save ctrl+s")
                .iter()
                .any(|row| row.id == "project.save")
        );
        assert!(
            search(&entries, "ショートカット")
                .iter()
                .any(|row| row.id == "help.shortcuts")
        );
        assert!(entries.iter().all(|row| !row.keys.contains('⌘')));
        let key = ShortcutHelpRow {
            id: "a".into(),
            keys: "Ctrl+S".into(),
            label_ja: "保存".into(),
            keywords_en: "save".into(),
            duplicate: true,
            assigned: true,
        };
        assert_eq!(search(&[key], "SAVE").len(), 1);
        assert_eq!(
            entries
                .iter()
                .find(|row| row.id == "help.shortcuts")
                .unwrap()
                .keys,
            "未割当"
        );
        assert!(
            entries
                .iter()
                .any(|row| row.keys == "?" && row.label_ja.contains("ノード"))
        );
    }
}
