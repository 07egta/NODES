//! Source-level copy fixtures for the primary desktop controls.
//! These assert visible labels and hints, not glyph coverage or layout.
const APP: &str = include_str!("../src/app.rs");

fn assert_copy(fragment: &str) {
    assert!(APP.contains(fragment), "missing UI copy: {fragment}");
}

fn assert_tool_copy(tool: &str, label: &str, tip: &str) {
    let anchor = format!("melt::Tool::{tool},");
    let (_, tail) = APP.split_once(&anchor).expect("toolbar action exists");
    let mut args = tail.lines().skip(1).map(str::trim);
    assert_eq!(args.next().unwrap(), format!("\"{label}\","));
    assert_eq!(args.next().unwrap(), format!("\"{tip}\","));
}

#[test]
fn japanese_toolbar_distinguishes_canvas_grid_and_minimap() {
    assert_tool_copy("Grid", "グリッド", "キャンバスのグリッドを切り替える");
    assert_tool_copy("Map", "ミニマップ", "キャンバスのミニマップを切り替える");
    assert_tool_copy(
        "Cube",
        "3D",
        "3D プレビューと設定パネルの表示を切り替える",
    );
    assert_tool_copy(
        "Library",
        "ライブラリ",
        "ノードライブラリの表示を切り替える",
    );
    assert_copy(".checkbox(&mut minimap, \"ミニマップ（10ノード以上）\")");
}

#[test]
fn fit_labels_keep_selection_and_whole_canvas_distinct() {
    assert_copy("ui.button(\"全体表示  F\")");
    assert_copy("ui.button(\"選択にズーム  Shift+F\")");
    assert_tool_copy("Fit", "全体", "全体表示（ノードと3D形状を画面に収める）  F");
    assert_copy(".on_hover_text(\"全体表示（すべてのノードを画面に収める） · F\")");
    assert_copy(".on_hover_text(\"全体表示（形状を画面に収める） · F\")");
    assert_copy(".on_hover_text(\"選択にズーム（選択ノードを画面に収める） · Shift+F\")");
}

#[test]
fn snap_menu_and_feedback_use_the_same_term() {
    assert_copy("ui.checkbox(&mut self.canvas.snap, \"グリッドスナップ\")");
    assert_copy("\"グリッドスナップ：有効（ノードを離すとグリッドの点に揃います）\"");
    assert_copy("\"グリッドスナップ：無効\"");
}

#[test]
fn primary_menus_and_general_buttons_use_consistent_action_names() {
    for menu in ["ファイル", "編集", "表示", "ヘルプ"] {
        assert_copy(&format!("ui.menu_button(\"{menu}\","));
    }
    for label in ["開く  Ctrl+O", "保存  Ctrl+S", "名前を付けて保存"] {
        assert_copy(&format!("ui.button(\"{label}\")"));
    }
    assert_copy("egui::Button::new(\"元に戻す  Ctrl+Z\")");
    assert_copy("egui::Button::new(\"やり直す  Ctrl+Y\")");
    assert_copy("egui::Button::new(\"グループ化  Ctrl+G\")");
    assert_copy(".button(\"グループ化\")");
    // A group frame is not the separate cluster-like operation.
    assert_copy(".button(\"まとめる\")");
    assert_copy("egui::Button::new(\"接続して追加\")");
    assert_copy("ui.button(\"ファイルを選択\")");
}
