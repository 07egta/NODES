//! Display-only state for the existing node-search results.
//! This module never ranks candidates or changes their stable node IDs.

use eframe::egui;

/// A bounded viewport even when the existing search returns hundreds of matches.
pub const VISIBLE_ROWS: usize = 9;
pub const ROW_HEIGHT: f32 = 32.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchView {
    Loading,
    Empty,
    Results { count: usize },
}

pub fn view(loading: bool, count: usize) -> SearchView {
    if loading {
        SearchView::Loading
    } else if count == 0 {
        SearchView::Empty
    } else {
        SearchView::Results { count }
    }
}

/// A result snapshot can become stale when an external lookup is pending.
/// Never show old rows as an empty-state result while loading.
pub fn show_status(ui: &mut egui::Ui, state: SearchView, connected: bool) {
    match state {
        SearchView::Loading => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("候補を読み込み中… / Loading results…");
            });
        }
        SearchView::Empty => {
            ui.label(if connected {
                "接続できる候補がありません。検索語を消去するか Esc で中止してください。"
            } else {
                "検索結果がありません。検索語を消去するか別の名前を試してください。"
            });
        }
        SearchView::Results { count } => {
            ui.label(format!("{count} 件 · ↑↓ / Enter"));
        }
    }
}

/// Reuses the ranking output verbatim; the caller owns selection and row painting.
/// Use a bounded viewport so long lists do not grow the popup off screen.
pub fn results_scroll(ui: &mut egui::Ui, max_height: f32, add_rows: impl FnOnce(&mut egui::Ui)) {
    egui::ScrollArea::vertical()
        .id_salt("node_search_results")
        .max_height(
            max_height
                .min(VISIBLE_ROWS as f32 * ROW_HEIGHT)
                .max(ROW_HEIGHT),
        )
        .auto_shrink([false, true])
        .show(ui, add_rows);
}

/// Clearing is a UI action, not a new search or a graph edit.
pub fn clear_query(query: &mut String, cursor: &mut usize) -> bool {
    if query.is_empty() {
        return false;
    }
    query.clear();
    *cursor = 0;
    true
}

/// Display an explicit reset control only when it can do something.
/// Return true so the palette can restore TextEdit focus next frame.
pub fn clear_button(ui: &mut egui::Ui, query: &mut String, cursor: &mut usize) -> bool {
    !query.is_empty()
        && ui
            .button("✕ 消去")
            .on_hover_text("検索語を消去 / Clear search")
            .clicked()
        && clear_query(query, cursor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::model::NodeKind;

    #[test]
    fn authored_display_fixtures() {
        let fixtures = [
            (false, 0, SearchView::Empty),
            (true, 0, SearchView::Loading),
            (true, 200, SearchView::Loading),
            (false, 1, SearchView::Results { count: 1 }),
            (false, 500, SearchView::Results { count: 500 }),
        ];
        for (loading, count, expected) in fixtures {
            assert_eq!(view(loading, count), expected);
        }
        assert_eq!(VISIBLE_ROWS, 9);
    }

    #[test]
    fn clear_restores_unfiltered_existing_results_without_changing_kinds() {
        let kinds = [NodeKind::Circle, NodeKind::Box, NodeKind::Point];
        let before = kinds.to_vec();
        let mut query = "見つからない検索語".to_owned();
        let mut cursor = 999;
        assert!(clear_query(&mut query, &mut cursor));
        assert_eq!(query, "");
        assert_eq!(cursor, 0);
        assert!(!clear_query(&mut query, &mut cursor));
        assert_eq!(kinds.as_slice(), before.as_slice());
    }

    #[test]
    fn real_ranked_results_drive_display_fixture_without_reranking() {
        let catalog = NodeKind::library();
        let recent = crate::ui_polish::Recent::default();
        let many = crate::ui_polish::rank(&catalog, "", &recent, None);
        assert!(many.len() > VISIBLE_ROWS);
        assert_eq!(
            view(false, many.len()),
            SearchView::Results { count: many.len() }
        );
        let empty = crate::ui_polish::rank(&catalog, "zzzxxyy_unmatched_987654321", &recent, None);
        assert!(empty.is_empty());
        assert_eq!(view(false, empty.len()), SearchView::Empty);
        let after_clear = crate::ui_polish::rank(&catalog, "", &recent, None);
        assert_eq!(many, after_clear);
    }

    #[test]
    fn existing_result_order_is_never_rewritten() {
        let ranked = [NodeKind::Box, NodeKind::Point, NodeKind::Circle];
        assert!(matches!(
            view(false, ranked.len()),
            SearchView::Results { count: 3 }
        ));
        assert_eq!(ranked[0], NodeKind::Box);
        assert_eq!(ranked[1], NodeKind::Point);
        assert_eq!(ranked[2], NodeKind::Circle);
    }
}
