//! Data shape (item / list / tree) and the 値を見る viewer.
//!
//! Everything here reads the latest evaluation the app already holds; nothing evaluates.
use crate::theme;
use eframe::egui::{self, RichText};
use nodes::gcode_job::GcodeJob;
use nodes::model::{Tree, Value};
use std::{
    collections::VecDeque,
    sync::{Arc, Weak},
};

#[path = "brep_inspector_ui.rs"]
mod brep_inspector_ui;
mod inspection;

/// Limit used only by the compact test fixture, not the paginated viewer.
#[cfg(test)]
const MAX_ROWS: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataShape {
    /// No values at all (also the output of a disabled node).
    Empty,
    /// Exactly one value in one branch.
    Item,
    /// One branch holding several values.
    List(usize),
    /// More than one branch.
    Tree { branches: usize, items: usize },
}

pub fn shape_of(tree: &Tree) -> DataShape {
    shape_from_counts(tree.branches.len(), tree.item_count())
}

fn shape_from_counts(branches: usize, items: usize) -> DataShape {
    if branches > 1 {
        DataShape::Tree { branches, items }
    } else if items == 0 {
        DataShape::Empty
    } else if items == 1 {
        DataShape::Item
    } else {
        DataShape::List(items)
    }
}

impl DataShape {
    /// Short text for the badge next to an output port: "1", "12", "{3}×12".
    #[cfg(test)]
    pub fn badge(self) -> String {
        match self {
            Self::Empty => "0".into(),
            Self::Item => "1".into(),
            Self::List(n) => n.to_string(),
            Self::Tree { branches, items } => format!("{{{branches}}}×{items}"),
        }
    }
    /// Plain Japanese explanation used in tooltips and the viewer.
    pub fn describe(self) -> String {
        match self {
            Self::Empty => "空（値なし）".into(),
            Self::Item => "1 個の値".into(),
            Self::List(n) => format!("リスト（{n} 個）"),
            Self::Tree { branches, items } => {
                format!("ツリー（{branches} 本の枝 · 合計 {items} 個）")
            }
        }
    }
}

pub fn path_text(path: &[u32]) -> String {
    let inner: Vec<String> = path.iter().map(|x| x.to_string()).collect();
    format!("{{{}}}", inner.join(";"))
}

/// A compact preview; full-precision text is available separately for copying.
fn compact_number(value: f64) -> String {
    let magnitude = value.abs();
    if value.is_finite() && value != 0.0 && !(1e-4..1e6).contains(&magnitude) {
        let preview = format!("{value:.4e}");
        if preview
            .parse::<f64>()
            .is_ok_and(|rounded| rounded.is_finite() && rounded != 0.0)
        {
            preview
        } else {
            // Rounding f64::MAX upward to five significant digits would describe
            // an infinite parsed value. Shortest scientific text stays bounded
            // and retains a finite, nonzero value even at the range endpoints.
            format!("{value:e}")
        }
    } else {
        // Keep ordinary four-place values and the existing sign of zero.
        format!("{value:.4}")
    }
}

/// Shortest scientific text recovers each finite component when parsed again.
/// Unlike default decimal display, very small values do not expand to long rows.
fn full_value_text(value: &Value) -> Option<String> {
    match value {
        Value::Number(value) => Some(format!("{value:e}")),
        Value::Point(p) => Some(format!("({:e}, {:e}, {:e})", p[0], p[1], p[2])),
        _ => None,
    }
}

#[cfg(test)]
thread_local! {
    static UI_GCODE_SUMMARY_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
fn build_gcode_summary(job: &GcodeJob) -> String {
    #[cfg(test)]
    UI_GCODE_SUMMARY_CALLS.with(|n| n.set(n.get() + 1));
    job.summary()
}

pub fn value_text(value: &Value) -> String {
    match value {
        Value::Number(v) => compact_number(*v),
        Value::Point(p) => format!(
            "({}, {}, {})",
            compact_number(p[0]),
            compact_number(p[1]),
            compact_number(p[2])
        ),
        Value::Plane(p) => format!(
            "平面 · 原点 ({}, {}, {})",
            compact_number(p.origin[0]),
            compact_number(p.origin[1]),
            compact_number(p.origin[2])
        ),
        Value::Curve(c) => format!(
            "{} · 表示 {} 点 · {}",
            match c.geometry.as_ref() {
                Some(g) if g.as_nurbs().is_some() => "NURBS",
                Some(_) => "解析曲線",
                None => "折れ線（近似を含む）",
            },
            c.points.len(),
            if c.closed { "閉じた" } else { "開いた" }
        ),
        Value::Mesh(m) => format!(
            "メッシュ · {} 頂点 / {} 三角形",
            m.vertices.len(),
            m.triangles.len()
        ),
        Value::Surface(s) => format!("数学曲面 · {} · UV 0–1", s.geometry().name()),
        Value::Brep(b) => {
            // This formatter runs in live rows and hover on every paint.
            // Keep volume measurement on the explicit volume node.
            if b.body().is_mesh() {
                let mesh = b.preview();
                let status = if b.is_closed() {
                    "閉じたメッシュ"
                } else {
                    "開いたメッシュ"
                };
                return format!(
                    "メッシュ由来 · {} 頂点 / {} 三角形 · {status}",
                    mesh.vertices.len(),
                    mesh.triangles.len()
                );
            }
            let status = if b.is_closed() {
                "位相が閉じた形状"
            } else if b.native_is_closed() {
                "位相は閉じています・表示メッシュは水密ではありません"
            } else {
                "開いた面"
            };
            format!(
                "厳密 B-rep · {} 面 / {} 稜線 · {status}",
                b.face_count(),
                b.edge_count()
            )
        }
        Value::Cage(c) => format!(
            "SubD ケージ · {} 点 / {} 面{}",
            c.vertices().len(),
            c.faces().len(),
            if c.grid().is_some() {
                " · 格子（NURBS 変換可）"
            } else {
                ""
            }
        ),
        Value::Gcode(j) => build_gcode_summary(j),
        Value::Solid(s) => format!(
            "閉じた B-rep · {} 面 / {} 稜線 · 体積 {}",
            s.brep().shell().faces().len(),
            s.brep().edges().len(),
            compact_number(s.volume())
        ),
    }
}

fn probe_value_text(value: &Value) -> String {
    let Value::Gcode(job) = value else {
        return match value {
            Value::Number(_) | Value::Point(_) => {
                format!("{} · {}", value.kind().label(), value_text(value))
            }
            _ => value_text(value),
        };
    };
    // Hover only needs counts. Keep multiline messages and the point/path
    // traversal in the full Values viewer.
    let mut summary = format!("Gコード · 経路 {} 本", job.paths.len());
    if job.paths.is_empty() && !job.slices.is_empty() {
        summary.push_str(&format!(" · 輪切り {} 層", job.slices.len()));
    }
    if !job.notes.is_empty() {
        summary.push_str(&format!(" · 診断 {} 件", job.notes.len()));
    }
    summary
}

/// Compact, bounded probe shared by wire and output-port tooltips.
fn probe_lines(tree: &Tree) -> Vec<String> {
    const BRANCH_LIMIT: usize = 4;
    const ITEM_LIMIT: usize = 3;
    let mut lines = vec![format!(
        "{} 枝 / {} 個",
        tree.branches.len(),
        tree.item_count()
    )];
    for (path, items) in tree.branches.iter().take(BRANCH_LIMIT) {
        lines.push(format!(
            "{} · {} 個",
            inspection::path_preview(path),
            items.len()
        ));
        for value in items.iter().take(ITEM_LIMIT) {
            // Keep the tooltip narrow even for a long textual geometry summary.
            let preview: String = probe_value_text(value).chars().take(96).collect();
            lines.push(format!("  {preview}"));
        }
        if items.len() > ITEM_LIMIT {
            lines.push(format!("  … 残り {} 個", items.len() - ITEM_LIMIT));
        }
    }
    if tree.branches.len() > BRANCH_LIMIT {
        lines.push(format!("… 残り {} 枝", tree.branches.len() - BRANCH_LIMIT));
    }
    lines
}

pub fn show_probe(ui: &mut egui::Ui, tree: &Tree) {
    for line in probe_lines(tree) {
        ui.label(theme::small(line));
    }
}

// One bounded cache per context, not one temp entry for every scrolled row.
const GCODE_SUMMARY_ENTRIES: usize = 16;
const GCODE_SUMMARY_MAX_BYTES: usize = 16 * 1024;

#[derive(Clone, Default)]
struct PinnedGcodeSummaries(VecDeque<(Weak<GcodeJob>, String)>);

impl PinnedGcodeSummaries {
    fn text(&mut self, job: &Arc<GcodeJob>) -> String {
        // Never keep the path/preview data alive for a previously edited or
        // closed project. Counts alone do not identify changes to warnings.
        let key = Arc::downgrade(job);
        if let Some(index) = self.0.iter().position(|(old, _)| key.ptr_eq(old))
            && let Some(entry) = self.0.remove(index)
        {
            let text = entry.1.clone();
            self.0.push_front(entry);
            return text;
        }
        self.0.retain(|(old, _)| old.strong_count() != 0);
        let text = build_gcode_summary(job);
        if text.capacity() <= GCODE_SUMMARY_MAX_BYTES {
            self.0.push_front((key, text.clone()));
            self.0.truncate(GCODE_SUMMARY_ENTRIES);
        }
        text
    }
}
fn cached_row_text(ui: &egui::Ui, value: &Value) -> String {
    if let Value::Gcode(job) = value {
        ui.data_mut(|data| {
            data.get_temp_mut_or_default::<PinnedGcodeSummaries>(egui::Id::new(
                "pinned-gcode-summaries",
            ))
            .text(job)
        })
    } else {
        value_text(value)
    }
}

fn show_value(ui: &mut egui::Ui, value: &Value) {
    let label = RichText::new(cached_row_text(ui, value))
        .size(11.)
        .monospace();
    if !matches!(value, Value::Number(_) | Value::Point(_)) {
        ui.label(label);
        return;
    }
    // Detail formatting is lazy: a large viewer does not allocate full text for
    // every value each frame. The click sense is required for a context menu.
    ui.add(egui::Label::new(label).sense(egui::Sense::click()))
        .on_hover_ui(|ui| {
            ui.label("詳しい値");
            if let Some(text) = full_value_text(value) {
                ui.monospace(text);
            }
            ui.label(theme::small("右クリックで、この精度の値をコピー"));
        })
        .context_menu(|ui| {
            // Escape dismisses the menu even if a pointer release arrives
            // in the same frame as cancellation.
            if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                return;
            }
            if ui.button("詳しい値をコピー").clicked() {
                if let Some(text) = full_value_text(value) {
                    ui.ctx().copy_text(text);
                }
                ui.close();
            }
        });
}

/// One row of the viewer: branch path, item index (None for an empty branch), text.
#[cfg(test)]
pub struct Row {
    pub path: String,
    pub index: Option<usize>,
    pub text: String,
}

/// The first `limit` rows and the number of rows left out.
#[cfg(test)]
pub fn rows(tree: &Tree, limit: usize) -> (Vec<Row>, usize) {
    let mut out = Vec::new();
    let mut hidden = 0usize;
    for (path, values) in &tree.branches {
        if values.is_empty() {
            if out.len() < limit {
                out.push(Row {
                    path: path_text(path),
                    index: None,
                    text: "（空の枝）".into(),
                });
            } else {
                hidden = hidden.saturating_add(1);
            }
            continue;
        }
        for (index, value) in values.iter().enumerate() {
            if out.len() < limit {
                out.push(Row {
                    path: path_text(path),
                    index: Some(index),
                    text: value_text(value),
                });
            } else {
                hidden = hidden.saturating_add(1);
            }
        }
    }
    (out, hidden)
}

const BRANCH_PAGE: usize = 32;
const ITEM_PAGE: usize = 100;

fn parse_page_number(text: &str) -> Option<f64> {
    let page = text.trim().chars().try_fold(0_u32, |page, ch| {
        let digit = match ch {
            '0'..='9' => u32::from(ch) - u32::from('0'),
            '０'..='９' => u32::from(ch) - u32::from('０'),
            _ => return None,
        };
        page.checked_mul(10)?.checked_add(digit)
    })?;
    (page > 0).then(|| f64::from(page))
}

fn page_bounds(count: usize, requested: usize, size: usize) -> (usize, usize, usize) {
    let last = count.saturating_sub(1) / size;
    let page = requested.min(last);
    let start = page * size;
    (page, start, start.saturating_add(size).min(count))
}

fn page_control(ui: &mut egui::Ui, id: egui::Id, count: usize, size: usize) -> (usize, usize) {
    let requested = ui.data_mut(|d| d.get_temp::<usize>(id).unwrap_or_default());
    let (mut page, _, _) = page_bounds(count, requested, size);
    let last = count.saturating_sub(1) / size;
    if last > 0 {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(page > 0, egui::Button::new("前へ"))
                .clicked()
            {
                page -= 1;
            }
            if ui
                .add_enabled(page < last, egui::Button::new("次へ"))
                .clicked()
            {
                page += 1;
            }
            let mut display_page = page + 1;
            ui.add(
                egui::DragValue::new(&mut display_page)
                    .range(1..=last + 1)
                    .custom_parser(parse_page_number)
                    .update_while_editing(false)
                    .prefix("ページ "),
            )
            .on_hover_text("ページ番号を入力して Enter");
            ui.label(format!("/ {}", last + 1));
            page = display_page - 1;
        });
    }
    let (page, start, end) = page_bounds(count, page, size);
    ui.data_mut(|d| d.insert_temp(id, page));
    (start, end)
}

/// Scrollable, paginated view of a node's output tree. No values are truncated
/// permanently: branch and item pages can reach every entry, including empty paths.
pub fn show_tree(ui: &mut egui::Ui, tree: &Tree, salt: &str, max_height: f32) {
    show_tree_impl(ui, tree, salt, max_height, None);
}

/// The serial belongs to the app's immutable adopted evaluation. Cache only
/// the count summary, not a Tree, Value, geometry payload or raw pointer.
pub fn show_tree_snapshot(
    ui: &mut egui::Ui,
    tree: &Tree,
    salt: &str,
    max_height: f32,
    serial: u64,
    node: nodes::model::NodeId,
) {
    show_tree_impl(ui, tree, salt, max_height, Some((serial, node)));
}

#[cfg(test)]
thread_local! {
    static SUMMARY_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn tree_summary(
    ui: &egui::Ui,
    tree: &Tree,
    salt: &str,
    snapshot: Option<(u64, nodes::model::NodeId)>,
) -> inspection::Summary {
    let id = ui.make_persistent_id((salt, "tree_summary"));
    if let Some(key) = snapshot
        && let Some((cached_key, summary)) =
            ui.data(|d| d.get_temp::<((u64, nodes::model::NodeId), inspection::Summary)>(id))
        && cached_key == key
    {
        return summary;
    }
    #[cfg(test)]
    SUMMARY_SCANS.with(|count| count.set(count.get() + 1));
    let summary = inspection::Summary::from_tree(tree);
    if let Some(key) = snapshot {
        ui.data_mut(|d| d.insert_temp(id, (key, summary)));
    }
    summary
}

fn show_tree_impl(
    ui: &mut egui::Ui,
    tree: &Tree,
    salt: &str,
    max_height: f32,
    snapshot: Option<(u64, nodes::model::NodeId)>,
) {
    let summary = tree_summary(ui, tree, salt, snapshot);
    let shape = shape_from_counts(summary.branches, summary.items);
    ui.label(
        RichText::new(format!("形: {}", shape.describe()))
            .size(12.)
            .color(theme::teal()),
    );
    ui.label(theme::small(format!(
        "{} 枝 · {} 要素",
        summary.branches, summary.items
    )));
    ui.label(theme::small(summary.kind_text()));
    if summary.empty_branches != 0 {
        ui.label(theme::small(format!("空の枝: {}", summary.empty_branches)));
    }
    if tree.branches.is_empty() {
        ui.label(theme::small("値はありません。"));
        return;
    }
    ui.label(theme::small("数値・座標：かざして詳細、右クリックでコピー"));
    let inspection_id = ui.make_persistent_id((salt, "brep_inspection"));
    let mut inspection =
        ui.data_mut(|data| data.get_temp::<brep_inspector_ui::Inspection>(inspection_id));
    if inspection
        .as_ref()
        .is_some_and(|item| !item.matches_tree(tree))
    {
        inspection = None;
        ui.data_mut(|data| data.remove::<brep_inspector_ui::Inspection>(inspection_id));
    }
    let branch_page_id = ui.make_persistent_id((salt, "branches"));
    let previous_page = ui.data_mut(|d| d.get_temp::<usize>(branch_page_id).unwrap_or_default());
    let (start, end) = page_control(ui, branch_page_id, tree.branches.len(), BRANCH_PAGE);
    let scroll = egui::ScrollArea::vertical();
    // The branch controls sit outside the scroll area. Opening another page
    // must show that page's first branch without moving the scroll on idle frames.
    let scroll = if start / BRANCH_PAGE != previous_page {
        scroll.vertical_scroll_offset(0.)
    } else {
        scroll
    };
    scroll
        .id_salt(("data_view_scroll", salt))
        .max_height(max_height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for (path, values) in tree.branches.iter().skip(start).take(end - start) {
                // CollapsingHeader otherwise extends the whole branch to the unbroken
                // path width, so even its child values stop wrapping inside the panel.
                let width =
                    (ui.available_width() - ui.spacing().indent - ui.spacing().button_padding.x)
                        .max(1.);
                let caption = |name: String| {
                    egui::WidgetText::from(format!("{name} · {} 件", values.len())).into_galley(
                        ui,
                        Some(egui::TextWrapMode::Wrap),
                        width,
                        egui::TextStyle::Button,
                    )
                };
                let full = caption(path_text(path));
                let compact = full.rows.len() > 3 && path.len() > 2;
                let header = if compact {
                    caption(format!("{{{};…;{}}}", path[0], path[path.len() - 1]))
                } else {
                    full
                };
                let branch = egui::CollapsingHeader::new(header)
                    .id_salt((salt, path))
                    .default_open(tree.branches.len() == 1)
                    .show(ui, |ui| {
                        if compact {
                            ui.collapsing("パス全体", |ui| {
                                ui.label(path_text(path));
                            });
                        }
                        if values.is_empty() {
                            ui.label(theme::small("（空の枝）"));
                            return;
                        }
                        let item_page_id = ui.make_persistent_id((salt, path, "items"));
                        let page_top = ui.next_widget_position();
                        let (first, last) = page_control(ui, item_page_id, values.len(), ITEM_PAGE);
                        for (i, value) in values.iter().enumerate().skip(first).take(last - first) {
                            ui.push_id((salt, path, i), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!("[{i}]"))
                                            .size(11.)
                                            .color(theme::muted()),
                                    );
                                    if let Value::Brep(body) = value
                                        && ui
                                            .add_enabled(
                                                !brep_inspector_ui::busy(),
                                                egui::Button::new("形状検査").small(),
                                            )
                                            .on_hover_text("面・稜線と表示メッシュを確認します。")
                                            .clicked()
                                        && let Some(next) = brep_inspector_ui::Inspection::start(
                                            body,
                                            path,
                                            i,
                                            ui.ctx(),
                                        )
                                    {
                                        inspection = Some(next);
                                    }
                                    // Keep pages and open branch headers stable, but
                                    // never reuse a menu from the previous result's row.
                                    ui.push_id(("published_value", snapshot), |ui| {
                                        show_value(ui, value);
                                    });
                                });
                                if let Some(item) = &inspection
                                    && item.is_at(path, i)
                                {
                                    item.show(ui);
                                }
                            });
                        }
                        if last < values.len() {
                            let next = ui
                                .push_id((salt, path, "item_page_footer"), |ui| {
                                    ui.button("次の項目ページ")
                                })
                                .inner;
                            if next.clicked() {
                                ui.data_mut(|data| {
                                    data.insert_temp(item_page_id, last / ITEM_PAGE)
                                });
                                next.surrender_focus();
                                ui.scroll_to_rect_animation(
                                    egui::Rect::from_min_size(page_top, egui::vec2(1., 1.)),
                                    Some(egui::Align::Min),
                                    egui::style::ScrollAnimation::none(),
                                );
                            }
                        }
                    });
                if compact {
                    branch.header_response.on_hover_ui(|ui| {
                        ui.label(path_text(path));
                    });
                }
            }
        });
    if let Some(inspection) = inspection {
        ui.data_mut(|data| data.insert_temp(inspection_id, inspection));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn pinned_gcode_cache_evicts_and_does_not_retain_unbounded_text() {
        use nodes::gcode_job::{Issue, Preset, Printer};
        let make = |len| {
            let mut job = GcodeJob::new(Printer::from_preset(Preset::GenericMarlin));
            job.notes.push(Issue {
                error: false,
                text: "x".repeat(len),
            });
            Arc::new(job)
        };
        let mut cache = PinnedGcodeSummaries::default();
        let mut jobs = Vec::new();
        for _ in 0..(GCODE_SUMMARY_ENTRIES + 2) {
            let job = make(8);
            assert_eq!(cache.text(&job), job.summary());
            jobs.push(job);
        }
        assert_eq!(cache.0.len(), GCODE_SUMMARY_ENTRIES);
        assert!(
            !cache
                .0
                .iter()
                .any(|(key, _)| key.ptr_eq(&Arc::downgrade(&jobs[0])))
        );
        let large = make(GCODE_SUMMARY_MAX_BYTES);
        assert_eq!(cache.text(&large), large.summary());
        assert_eq!(Arc::weak_count(&large), 0);
        let last = jobs.pop().unwrap();
        let hold = Arc::downgrade(&last);
        assert!(cache.0.front().unwrap().0.ptr_eq(&hold));
        drop(last);
        assert!(hold.upgrade().is_none());
        cache.text(&large);
        assert!(!cache.0.iter().any(|(key, _)| key.ptr_eq(&hold)));
    }

    #[test]
    fn pinned_view_reuses_one_summary_and_releases_replaced_jobs() {
        use nodes::gcode_job::{GcodeJob, Issue, PathKind, PathSeg, Preset, Printer};
        use std::sync::Arc;
        let job = |message: &str| {
            let mut t = GcodeJob::new(Printer::from_preset(Preset::GenericMarlin));
            t.paths = (0..16_000)
                .map(|i| PathSeg {
                    pts: vec![[0.0, 0.0, 0.0], [1.0, 1.0, 0.0]],
                    kind: PathKind::Outer,
                    layer: i % 64,
                    rank: 0,
                    closed: false,
                })
                .collect();
            t.notes.push(Issue {
                error: false,
                text: message.into(),
            });
            Arc::new(t)
        };
        let ctx = egui::Context::default();
        crate::theme::configure(&ctx, crate::theme::Mode::Dark);
        let seen = |v: &Value| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(560., 520.),
                    )),
                    ..Default::default()
                },
                |c| {
                    egui::CentralPanel::default().show(c, |ui| show_value(ui, v));
                },
            )
        };
        fn includes(shape: &egui::Shape, text: &str) -> bool {
            match shape {
                egui::Shape::Text(t) => t.galley.text().contains(text),
                egui::Shape::Vec(s) => s.iter().any(|x| includes(x, text)),
                _ => false,
            }
        }
        let includes_frame =
            |f: &egui::FullOutput, s| f.shapes.iter().any(|a| includes(&a.shape, s));
        let old = job("前の作品だけの注意");
        let old_weak = Arc::downgrade(&old);
        let mut value = Value::Gcode(old);
        let before = UI_GCODE_SUMMARY_CALLS.with(|n| n.get());
        for _ in 0..60 {
            let f = seen(&value);
            assert!(includes_frame(&f, "経路 16000 本"));
            assert!(includes_frame(&f, "前の作品だけの注意"));
        }
        assert_eq!(
            UI_GCODE_SUMMARY_CALLS.with(|n| n.get()) - before,
            1,
            "stable painted frames should build the full summary only once"
        );
        value = Value::Gcode(job("次の作品だけの注意"));
        assert!(
            old_weak.upgrade().is_none(),
            "editor retained the large previous job"
        );
        for _ in 0..5 {
            let f = seen(&value);
            assert!(includes_frame(&f, "次の作品だけの注意"));
            assert!(!includes_frame(&f, "前の作品だけの注意"));
        }
        assert_eq!(
            UI_GCODE_SUMMARY_CALLS.with(|n| n.get()) - before,
            2,
            "new payload with equal path counts cannot reuse stale warnings"
        );
    }

    #[test]
    fn item_page_footer_does_not_change_another_branchs_page() {
        let ctx = egui::Context::default();
        let tree = numbers(&[(&[3], 105), (&[9], 105)]);
        let initial = viewer_frame(&ctx, &tree, vec![]);
        click_label(&ctx, &tree, &initial, "{3} · 105 件");
        let opened = viewer_frame(&ctx, &tree, vec![]);
        let row = visible_label(&opened, "[0]").expect("first branch opens at its first item");
        viewer_frame(&ctx, &tree, vec![egui::Event::PointerMoved(row)]);
        let wheel = |y| egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0., y),
            modifiers: egui::Modifiers::NONE,
        };
        for _ in 0..6 {
            viewer_frame(&ctx, &tree, vec![wheel(-620.)]);
        }
        let bottom = (0..36).fold(opened, |_, _| viewer_frame(&ctx, &tree, vec![]));
        assert!(visible_label(&bottom, "[99]").is_some());
        assert!(visible_label(&bottom, "次の項目ページ").is_some());
        click_label(&ctx, &tree, &bottom, "次の項目ページ");
        let advanced = viewer_frame(&ctx, &tree, vec![]);
        let first_next = visible_label(&advanced, "[100]").expect("the first branch advanced");
        assert!(visible_label(&advanced, "ページ 2").is_some());
        viewer_frame(&ctx, &tree, vec![egui::Event::PointerMoved(first_next)]);
        viewer_frame(&ctx, &tree, vec![wheel(-180.)]);
        let lower = (0..24).fold(advanced, |_, _| viewer_frame(&ctx, &tree, vec![]));
        click_label(&ctx, &tree, &lower, "{9} · 105 件");
        let open_other = viewer_frame(&ctx, &tree, vec![]);
        viewer_frame(&ctx, &tree, vec![wheel(-85.)]);
        let other = (0..24).fold(open_other, |_, _| viewer_frame(&ctx, &tree, vec![]));
        assert!(
            visible_label(&other, "[0]").is_some(),
            "next branch kept first item"
        );
        assert!(
            visible_label(&other, "ページ 1").is_some(),
            "next branch kept first page"
        );
    }

    #[test]
    fn item_page_footer_advances_once_and_returns_to_that_pages_first_row() {
        let ctx = egui::Context::default();
        let tree = numbers(&[(&[0], 205)]);
        let move_to_bottom = |first: &str, last: &str| {
            let frame = viewer_frame(&ctx, &tree, vec![]);
            let row = visible_label(&frame, first).expect("page should start at its first item");
            viewer_frame(&ctx, &tree, vec![egui::Event::PointerMoved(row)]);
            for _ in 0..6 {
                viewer_frame(
                    &ctx,
                    &tree,
                    vec![egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0., -620.),
                        modifiers: egui::Modifiers::NONE,
                    }],
                );
            }
            let bottom = (0..36).fold(frame, |_, _| viewer_frame(&ctx, &tree, vec![]));
            assert!(
                visible_label(&bottom, last).is_some(),
                "{last} not reachable"
            );
            assert!(
                visible_label(&bottom, first).is_none(),
                "wheel did not reach the page end"
            );
            bottom
        };
        let f = move_to_bottom("[0]", "[99]");
        assert!(visible_label(&f, "ページ 1").is_none());
        assert!(
            visible_label(&f, "次の項目ページ").is_some(),
            "item-page footer must be visible at the last row"
        );
        let idle = viewer_frame(&ctx, &tree, vec![]);
        assert!(visible_label(&idle, "[99]").is_some());
        assert!(visible_label(&idle, "[100]").is_none());
        assert!(visible_label(&idle, "次の項目ページ").is_some());
        click_label(&ctx, &tree, &idle, "次の項目ページ");
        let second = viewer_frame(&ctx, &tree, vec![]);
        assert!(visible_label(&second, "ページ 2").is_some());
        assert!(visible_label(&second, "[100]").is_some());
        assert!(visible_label(&second, "[200]").is_none());
        assert!(ctx.memory(|m| m.focused()).is_none());

        let f = move_to_bottom("[100]", "[199]");
        click_label(&ctx, &tree, &f, "次の項目ページ");
        let third = viewer_frame(&ctx, &tree, vec![]);
        assert!(visible_label(&third, "ページ 3").is_some());
        assert!(visible_label(&third, "[200]").is_some());
        assert!(visible_label(&third, "次の項目ページ").is_none());

        let smaller = numbers(&[(&[0], 4)]);
        let shrink = viewer_frame(&ctx, &smaller, vec![]);
        assert!(visible_label(&shrink, "[0]").is_some());
        assert!(visible_label(&shrink, "次の項目ページ").is_none());
        let expanded = viewer_frame(&ctx, &tree, vec![]);
        assert!(visible_label(&expanded, "ページ 1").is_some());
        assert!(visible_label(&expanded, "[0]").is_some());
        assert!(visible_label(&expanded, "[200]").is_none());
    }
    use super::*;
    use std::collections::BTreeMap;

    fn numbers(branches: &[(&[u32], usize)]) -> Tree {
        Tree {
            branches: branches
                .iter()
                .map(|(p, n)| {
                    (
                        p.to_vec(),
                        (0..*n).map(|i| Value::Number(i as f64)).collect(),
                    )
                })
                .collect::<BTreeMap<_, _>>(),
        }
    }

    // Exercise the actual Japanese Values UI, including scrolling and pointer hit-testing.
    fn viewer_frame(
        ctx: &egui::Context,
        tree: &Tree,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(460., 360.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_tree(ui, tree, "test", 140.);
                });
            },
        )
    }

    fn visible_label(frame: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        frame.shapes.iter().find_map(|clipped| {
            let egui::Shape::Text(shape) = &clipped.shape else {
                return None;
            };
            let pos = shape.visual_bounding_rect().center();
            (shape.galley.job.text == label && clipped.clip_rect.contains(pos)).then_some(pos)
        })
    }

    #[test]
    fn values_distinguish_closed_native_shells_from_open_surfaces() {
        use nodes::kernel_bridge::BrepValue;
        use solidcraft_geom::{Loop2, Plane, Region2, Vec2, Vec3};
        use solidcraft_kernel::{box_solid, join_apart, patch_region};
        use std::sync::Arc;

        let stop = || false;
        let a = box_solid(Vec3::ZERO, Vec3::new(2., 2., 2.)).unwrap();
        let gap = 2_f64.powi(-22);
        let b = box_solid(
            Vec3::new(2. + gap, 2. + gap, 0.),
            Vec3::new(3. + gap, 3. + gap, 2.),
        )
        .unwrap();
        let closed = Value::Brep(Arc::new(BrepValue::new(a.clone(), &stop).unwrap()));
        let closed_summary = value_text(&closed);
        assert!(closed_summary.ends_with("位相が閉じた形状"));
        assert!(!closed_summary.contains("体積"));
        let native = join_apart(&[a, b]).unwrap().unwrap();
        let brep = BrepValue::new(native, &stop).unwrap();
        assert!(brep.native_is_closed() && !brep.is_closed());
        let value = Value::Brep(Arc::new(brep));
        let expected = value_text(&value);
        let status = "位相は閉じています・表示メッシュは水密ではありません";
        assert!(expected.ends_with(status));
        assert!(!expected.contains("開いた面"));

        let ctx = egui::Context::default();
        let tree = Tree::single(value);
        viewer_frame(&ctx, &tree, vec![]);
        let frame = viewer_frame(&ctx, &tree, vec![]);
        assert!(visible_label(&frame, &expected).is_some());

        let region = Region2 {
            outer: Loop2::polygon(&[
                Vec2::new(0., 0.),
                Vec2::new(2., 0.),
                Vec2::new(2., 2.),
                Vec2::new(0., 2.),
            ]),
            holes: Vec::new(),
        };
        let sheet = BrepValue::new(patch_region(&Plane::XY, &region).unwrap(), &stop).unwrap();
        assert!(!sheet.native_is_closed());
        assert!(value_text(&Value::Brep(Arc::new(sheet))).ends_with("開いた面"));
    }

    #[test]
    fn mesh_source_reports_open_and_closed_without_passive_measurement() {
        use nodes::kernel_bridge::BrepValue;
        use solidcraft_geom::Vec3;
        use solidcraft_kernel::mesh_body;
        use std::sync::Arc;

        let positions = [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z];
        let triangles = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];
        for (faces, closed, status) in [
            (&triangles[..], true, "閉じたメッシュ"),
            (&triangles[..3], false, "開いたメッシュ"),
        ] {
            let body = mesh_body(&positions, faces).unwrap();
            let brep = BrepValue::new(body, &|| false).unwrap();
            assert!(brep.body().is_mesh());
            assert!(!brep.native_is_closed());
            assert_eq!(brep.is_closed(), closed);
            let value = Value::Brep(Arc::new(brep));
            let expected = format!("メッシュ由来 · 4 頂点 / {} 三角形 · {status}", faces.len());
            assert_eq!(value_text(&value), expected);
            let tree = Tree::single(value);
            assert!(probe_lines(&tree).contains(&format!("  {expected}")));
            let ctx = egui::Context::default();
            viewer_frame(&ctx, &tree, vec![]);
            let frame = viewer_frame(&ctx, &tree, vec![]);
            assert!(visible_label(&frame, &expected).is_some());
        }
    }

    fn click_label(
        ctx: &egui::Context,
        tree: &Tree,
        frame: &egui::FullOutput,
        label: &str,
    ) -> egui::FullOutput {
        let pos = visible_label(frame, label).expect("pagination button must be visible");
        viewer_frame(ctx, tree, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            viewer_frame(
                ctx,
                tree,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        viewer_frame(ctx, tree, vec![])
    }

    fn many_branches() -> Tree {
        Tree {
            branches: (0..64)
                .map(|i| (vec![i], vec![Value::Number(i as f64)]))
                .collect(),
        }
    }

    fn scroll_page_down(ctx: &egui::Context, tree: &Tree, first: &str) -> egui::FullOutput {
        let frame = viewer_frame(ctx, tree, vec![]);
        let row =
            visible_label(&frame, first).expect("a new page should start at its first branch");
        viewer_frame(ctx, tree, vec![egui::Event::PointerMoved(row)]);
        viewer_frame(
            ctx,
            tree,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0., -600.),
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let frame = (0..30).fold(frame, |_, _| viewer_frame(ctx, tree, vec![]));
        assert!(
            visible_label(&frame, first).is_none(),
            "wheel did not scroll the branch list"
        );
        frame
    }

    fn type_page(ctx: &egui::Context, tree: &Tree, label: &str, target: &str) -> egui::FullOutput {
        let initial = viewer_frame(ctx, tree, vec![]);
        click_label(ctx, tree, &initial, label);
        assert!(ctx.memory(|m| m.focused()).is_some());
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            pressed,
            modifiers,
            physical_key: None,
            repeat: false,
        };
        viewer_frame(
            ctx,
            tree,
            vec![
                key(egui::Key::A, true, egui::Modifiers::COMMAND),
                egui::Event::Text(target.into()),
            ],
        );
        viewer_frame(
            ctx,
            tree,
            vec![
                key(egui::Key::A, false, egui::Modifiers::COMMAND),
                key(egui::Key::Enter, true, egui::Modifiers::NONE),
            ],
        );
        viewer_frame(
            ctx,
            tree,
            vec![key(egui::Key::Enter, false, egui::Modifiers::NONE)],
        );
        viewer_frame(ctx, tree, vec![])
    }

    #[test]
    fn japanese_full_width_digit_selects_the_requested_page() {
        let ctx = egui::Context::default();
        let t = many_branches();
        let f = type_page(&ctx, &t, "ページ 1", "２");
        assert!(visible_label(&f, "ページ 2").is_some());
        assert!(visible_label(&f, "{32} · 1 件").is_some());
    }

    #[test]
    fn japanese_ime_commit_waits_for_page_editor_confirmation() {
        let ctx = egui::Context::default();
        let t = many_branches();
        let initial = viewer_frame(&ctx, &t, vec![]);
        click_label(&ctx, &t, &initial, "ページ 1");
        assert!(ctx.memory(|m| m.focused()).is_some());
        let key = |key, pressed, modifiers| egui::Event::Key {
            key,
            pressed,
            modifiers,
            physical_key: None,
            repeat: false,
        };
        viewer_frame(
            &ctx,
            &t,
            vec![key(egui::Key::A, true, egui::Modifiers::COMMAND)],
        );
        viewer_frame(
            &ctx,
            &t,
            vec![
                key(egui::Key::A, false, egui::Modifiers::COMMAND),
                egui::Event::Ime(egui::ImeEvent::Enabled),
                egui::Event::Ime(egui::ImeEvent::Preedit("２".into())),
            ],
        );
        let composing = viewer_frame(&ctx, &t, vec![]);
        assert!(visible_label(&composing, "{0} · 1 件").is_some());
        viewer_frame(
            &ctx,
            &t,
            vec![egui::Event::Ime(egui::ImeEvent::Commit("２".into()))],
        );
        let unsubmitted = viewer_frame(&ctx, &t, vec![]);
        assert!(visible_label(&unsubmitted, "{0} · 1 件").is_some());
        viewer_frame(
            &ctx,
            &t,
            vec![key(egui::Key::Enter, true, egui::Modifiers::NONE)],
        );
        viewer_frame(
            &ctx,
            &t,
            vec![key(egui::Key::Enter, false, egui::Modifiers::NONE)],
        );
        let confirmed = viewer_frame(&ctx, &t, vec![]);
        assert!(visible_label(&confirmed, "ページ 2").is_some());
        assert!(visible_label(&confirmed, "{32} · 1 件").is_some());
    }

    #[test]
    fn text_page_rejects_exponents_and_zero_without_changing_the_page() {
        let ctx = egui::Context::default();
        let t = many_branches();
        let f = type_page(&ctx, &t, "ページ 1", "2e1");
        assert!(visible_label(&f, "ページ 1").is_some());
        let f = type_page(&ctx, &t, "ページ 1", "２");
        assert!(visible_label(&f, "ページ 2").is_some());
        let f = type_page(&ctx, &t, "ページ 2", "０");
        assert!(visible_label(&f, "ページ 2").is_some());
    }

    #[test]
    fn typed_page_two_selects_the_displayed_second_branch_page_and_shrink_resets_it() {
        let ctx = egui::Context::default();
        let t = many_branches();
        let f = type_page(&ctx, &t, "ページ 1", "2");
        assert!(visible_label(&f, "ページ 2").is_some());
        assert!(visible_label(&f, "/ 2").is_some());
        assert!(visible_label(&f, "{32} · 1 件").is_some());
        let shrunk = Tree {
            branches: (0..3)
                .map(|i| (vec![i], vec![Value::Number(f64::from(i))]))
                .collect(),
        };
        viewer_frame(&ctx, &shrunk, vec![]);
        let expanded = viewer_frame(&ctx, &t, vec![]);
        assert!(visible_label(&expanded, "ページ 1").is_some());
        assert!(visible_label(&expanded, "{0} · 1 件").is_some());
    }

    #[test]
    fn typed_page_two_also_selects_the_displayed_second_value_page() {
        let ctx = egui::Context::default();
        let t = Tree {
            branches: [(
                vec![0],
                (0..140).map(|i| Value::Number(f64::from(i))).collect(),
            )]
            .into(),
        };
        let f = type_page(&ctx, &t, "ページ 1", "2");
        assert!(visible_label(&f, "ページ 2").is_some());
        assert!(visible_label(&f, "[100]").is_some());
        assert!(visible_label(&f, "[0]").is_none());
    }

    #[test]
    fn next_branch_page_starts_at_its_first_row_after_wheel_scrolling() {
        let ctx = egui::Context::default();
        let tree = many_branches();
        let scrolled = scroll_page_down(&ctx, &tree, "{0} · 1 件");
        let next = click_label(&ctx, &tree, &scrolled, "次へ");
        assert!(
            visible_label(&next, "ページ 2").is_some(),
            "Next must change the selected page"
        );
        assert!(
            visible_label(&next, "{32} · 1 件").is_some(),
            "Next hid the first branch on the new page"
        );
    }

    #[test]
    fn previous_branch_page_resets_scroll_but_an_ordinary_repaint_does_not() {
        let ctx = egui::Context::default();
        let tree = many_branches();
        let first = viewer_frame(&ctx, &tree, vec![]);
        click_label(&ctx, &tree, &first, "次へ");
        let scrolled = scroll_page_down(&ctx, &tree, "{32} · 1 件");
        let idle = viewer_frame(&ctx, &tree, vec![]);
        assert!(visible_label(&scrolled, "{63} · 1 件").is_some());
        assert_eq!(
            visible_label(&scrolled, "{63} · 1 件"),
            visible_label(&idle, "{63} · 1 件"),
        );
        assert!(visible_label(&idle, "{32} · 1 件").is_none());
        let previous = click_label(&ctx, &tree, &idle, "前へ");
        assert!(
            visible_label(&previous, "ページ 1").is_some(),
            "Previous must change the selected page"
        );
        assert!(
            visible_label(&previous, "{0} · 1 件").is_some(),
            "Previous hid the first branch on the new page"
        );
    }

    #[test]
    fn pages_cover_every_entry_and_clamp_after_tree_shrinks() {
        for (count, size) in [(0usize, 32usize), (1, 32), (32, 32), (33, 32), (1001, 100)] {
            let mut covered = Vec::new();
            for page in 0..=count.saturating_sub(1) / size {
                let (_, start, end) = page_bounds(count, page, size);
                covered.extend(start..end);
            }
            assert_eq!(covered, (0..count).collect::<Vec<_>>());
        }
        assert_eq!(page_bounds(3, usize::MAX, 32), (0, 0, 3));
        assert_eq!(page_bounds(101, 99, 100), (1, 100, 101));
    }

    #[test]
    fn gcode_hover_keeps_a_single_bounded_row_during_unrelated_ime() {
        use nodes::gcode_job::{GcodeJob, Issue, PathKind, PathSeg, Preset, Printer};
        let mut job = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCenter));
        job.paths.push(PathSeg {
            pts: vec![[0., 0., 0.2], [10., 10., 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        });
        job.notes = (0..10)
            .map(|i| Issue {
                error: i < 3,
                text: format!("詳細診断 {i}\n後続行{}", "あ".repeat(16_384)),
            })
            .collect();
        let value = Value::Gcode(std::sync::Arc::new(job));
        let tree = Tree::single(value.clone());
        assert!(value_text(&value).contains("詳細診断 0\n後続行"));
        assert_eq!(probe_lines(&tree)[2], "  Gコード · 経路 1 本 · 診断 10 件");

        fn labels(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push((t.galley.text().into(), t.visual_bounding_rect()))
                }
                egui::Shape::Vec(list) => {
                    for shape in list {
                        labels(shape, out);
                    }
                }
                _ => {}
            }
        }
        for native in [2., 3.] {
            let bounds =
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(780., 660.) / native);
            let ptr = bounds.right_bottom() - egui::vec2(18., 16.);
            let ctx = egui::Context::default();
            crate::theme::configure(&ctx, crate::theme::Mode::Dark);
            ctx.style_mut(|s| s.interaction.tooltip_delay = 0.);
            let editor = egui::Id::new("gcode_hover_separate_ime_editor");
            let mut draft = String::new();
            let mut text = Vec::new();
            for n in 0..8 {
                if n == 1 {
                    ctx.memory_mut(|m| m.request_focus(editor));
                }
                let mut events = vec![egui::Event::PointerMoved(ptr)];
                if n == 2 {
                    events.push(egui::Event::Ime(egui::ImeEvent::Enabled));
                    events.push(egui::Event::Ime(egui::ImeEvent::Preedit("仮".into())));
                }
                if n == 7 {
                    events.push(egui::Event::Ime(egui::ImeEvent::Commit("確定".into())));
                }
                let mut raw = egui::RawInput {
                    screen_rect: Some(bounds),
                    time: Some(f64::from(n) * 0.15),
                    events,
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(native);
                let out = ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.add(egui::TextEdit::singleline(&mut draft).id(editor));
                        ui.interact(
                            egui::Rect::from_center_size(ptr, egui::vec2(8., 8.)),
                            egui::Id::new("gcode_during_ime_hover"),
                            egui::Sense::hover(),
                        )
                        .on_hover_ui(|ui| {
                            ui.label("配線の値");
                            show_probe(ui, &tree);
                        });
                    });
                });
                assert!(
                    !out.platform_output
                        .commands
                        .iter()
                        .any(|c| matches!(c, egui::OutputCommand::CopyText(_)))
                );
                text.clear();
                for sc in out.shapes {
                    labels(&sc.shape, &mut text);
                }
                if n >= 3 {
                    assert_eq!(ctx.memory(|m| m.focused()), Some(editor));
                }
            }
            assert_eq!(draft, "確定");
            assert!(
                text.iter()
                    .any(|(s, _)| s.contains("経路 1 本 · 診断 10 件"))
            );
            assert!(!text.iter().any(|(s, _)| s.contains("詳細診断")));
            assert!(
                text.iter()
                    .all(|(_, ink)| bounds.expand(1.).contains_rect(*ink)),
                "{native}× viewport overflow: {text:?}"
            );
        }
    }

    #[test]
    fn probe_preserves_empty_branches_and_limits_preview_rows() {
        let tree = numbers(&[(&[0], 5), (&[1], 0), (&[2], 1), (&[3], 1), (&[4], 1)]);
        let lines = probe_lines(&tree);
        assert_eq!(lines[0], "5 枝 / 8 個");
        assert!(lines.iter().any(|line| line == "{1} · 0 個"));
        assert!(lines.iter().any(|line| line == "  … 残り 2 個"));
        assert_eq!(lines.last().map(String::as_str), Some("… 残り 1 枝"));
        assert!(!lines.iter().any(|line| line.starts_with("{4}")));
        assert_eq!(probe_lines(&Tree::default()), vec!["0 枝 / 0 個"]);
    }

    #[test]
    fn probe_labels_scalar_types_and_limits_deep_paths() {
        let mut tree = Tree::default();
        tree.branches.insert(
            (0..10_000).collect(),
            vec![Value::Number(1.0), Value::Point([1.0, 2.0, 3.0])],
        );
        let lines = probe_lines(&tree);
        assert_eq!(lines[0], "1 枝 / 2 個");
        assert_eq!(lines[1], "{0;1;2;3;…} (10000 段) · 2 個");
        assert!(lines[2].contains("数値"));
        assert!(lines[3].contains("点"));
        assert!(lines.iter().all(|line| line.len() < 256));
    }

    #[test]
    fn shapes_and_badges() {
        assert_eq!(shape_of(&Tree::default()), DataShape::Empty);
        assert_eq!(shape_of(&numbers(&[(&[0], 1)])).badge(), "1");
        assert_eq!(shape_of(&numbers(&[(&[0], 12)])).badge(), "12");
        assert_eq!(
            shape_of(&numbers(&[(&[0], 4), (&[1], 4), (&[2], 4)])).badge(),
            "{3}×12"
        );
    }

    #[test]
    fn rows_are_capped_and_counted() {
        let t = numbers(&[(&[0], 600), (&[1], 0)]);
        let (rows, hidden) = rows(&t, MAX_ROWS);
        assert_eq!(rows.len(), MAX_ROWS);
        assert_eq!(hidden, 101);
        assert_eq!(rows[0].text, "0.0000");
        assert_eq!(rows[0].path, "{0}");
        assert_eq!(rows[0].index, Some(0));
        assert_eq!(rows[MAX_ROWS - 1].index, Some(MAX_ROWS - 1));
    }

    #[test]
    fn numeric_previews_keep_extremes_nonzero_and_ordinary_values_readable() {
        for value in [
            5.00000001e-19,
            -5.00000001e-19,
            f64::from_bits(1),
            -f64::from_bits(1),
            f64::MIN_POSITIVE,
            -f64::MIN_POSITIVE,
            f64::MAX,
            -f64::MAX,
            1e6,
            -1e6,
            -1.2345678901234567e-200,
        ] {
            let preview = value_text(&Value::Number(value));
            assert!(preview.len() <= 24, "{preview}");
            assert!(preview.contains('e'), "{preview}");
            let parsed: f64 = preview.parse().unwrap();
            assert!(parsed.is_finite() && parsed != 0.0, "{preview}");
            assert_eq!(parsed.is_sign_negative(), value.is_sign_negative());
        }
        for (value, expected) in [
            (0.0, "0.0000"),
            (-0.0, "-0.0000"),
            (12.34567, "12.3457"),
            (-2.5, "-2.5000"),
            (1e-4, "0.0001"),
            (99_999.125, "99999.1250"),
        ] {
            assert_eq!(value_text(&Value::Number(value)), expected);
        }
        assert_eq!(
            value_text(&Value::Point([1., -0., -2.5])),
            "(1.0000, -0.0000, -2.5000)"
        );
        let point = value_text(&Value::Point([f64::MAX, f64::from_bits(1), -0.]));
        assert!(point.len() <= 3 * 24 + 6);
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(value_text(&Value::Number(value)).len() <= 24);
        }
    }

    #[test]
    fn full_number_and_coordinate_text_preserves_finite_values_exactly() {
        for value in [
            0.0,
            -0.0,
            f64::from_bits(1),
            -f64::from_bits(1),
            f64::MIN_POSITIVE,
            f64::MAX,
            -f64::MAX,
            5.00000001e-19,
            1.2345678901234567,
            std::f64::consts::PI,
        ] {
            let full = full_value_text(&Value::Number(value)).unwrap();
            assert!(full.len() <= 24, "{full}");
            assert_eq!(full.parse::<f64>().unwrap().to_bits(), value.to_bits());
        }
        let coordinates = [1.2345678901234567, f64::from_bits(1), -0.0];
        let full = full_value_text(&Value::Point(coordinates)).unwrap();
        assert!(full.len() <= 3 * 24 + 6);
        let components: Vec<_> = full
            .strip_prefix('(')
            .unwrap()
            .strip_suffix(')')
            .unwrap()
            .split(", ")
            .collect();
        assert_eq!(components.len(), 3);
        for (text, value) in components.into_iter().zip(coordinates) {
            assert_eq!(text.parse::<f64>().unwrap().to_bits(), value.to_bits());
        }
    }
}

#[cfg(test)]
mod snapshot_summary_tests {
    use super::*;

    #[test]
    fn counts_scan_once_per_revision_and_node_but_never_stay_stale() {
        let ctx = egui::Context::default();
        SUMMARY_SCANS.with(|count| count.set(0));
        let large = Tree {
            branches: (0..100)
                .map(|path| (vec![path], vec![Value::Number(1.); 1000]))
                .collect(),
        };
        let ordinary = Tree {
            branches: [(vec![0], vec![Value::Number(2.), Value::Point([0., 0., 0.])])].into(),
        };
        let frame = |tree: &Tree, snapshot| {
            let mut result = None;
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    result = Some(tree_summary(ui, tree, "same", snapshot));
                });
            });
            result.unwrap()
        };
        for _ in 0..16 {
            let result = frame(&large, Some((4, 8)));
            assert_eq!(
                (result.branches, result.items, result.counts[0]),
                (100, 100_000, 100_000)
            );
        }
        SUMMARY_SCANS.with(|count| assert_eq!(count.get(), 1));
        assert_eq!(frame(&ordinary, Some((4, 9))).counts[..2], [1, 1]);
        assert_eq!(frame(&ordinary, Some((5, 9))).items, 2);
        assert_eq!(frame(&large, None).items, 100_000);
        assert_eq!(frame(&ordinary, None).items, 2);
        SUMMARY_SCANS.with(|count| assert_eq!(count.get(), 5));
    }
}

#[cfg(test)]
mod snapshot_context_tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape};

    fn visible_label(out: &egui::FullOutput, wanted: &str) -> Option<Pos2> {
        fn search(shape: &Shape, clip: Rect, wanted: &str) -> Option<Pos2> {
            match shape {
                Shape::Text(text) if text.galley.text() == wanted => {
                    let point = text.visual_bounding_rect().center();
                    clip.contains(point).then_some(point)
                }
                Shape::Vec(shapes) => shapes.iter().rev().find_map(|s| search(s, clip, wanted)),
                _ => None,
            }
        }
        out.shapes
            .iter()
            .rev()
            .find_map(|s| search(&s.shape, s.clip_rect, wanted))
    }

    fn copied(out: &egui::FullOutput) -> Vec<&str> {
        out.platform_output
            .commands
            .iter()
            .filter_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn compact_path_keeps_the_point_in_view_and_can_reveal_the_exact_branch() {
        let mut path = vec![i32::MAX as u32; 10];
        path[3] = 7;
        let point = Value::Point([12345.678, -12345.678, 12345.678]);
        let caption = value_text(&point);
        let tree = Tree {
            branches: [(path.clone(), vec![point])].into(),
        };
        let ctx = egui::Context::default();
        theme::configure(&ctx, theme::Mode::Melt);
        theme::set_reduce_motion(&ctx, true);
        let draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(196., 400.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show_tree_snapshot(ui, &tree, "inspector", 240., 1, 12);
                    });
                },
            )
        };
        let _ = draw(vec![]);
        let compact = draw(vec![]);
        assert!(
            compact.shapes.iter().any(|shape| matches!(&shape.shape,
                Shape::Text(t) if t.galley.text() == caption && !t.galley.elided
                    && shape.clip_rect.contains_rect(Rect::from_min_size(t.pos, t.galley.size()))
            )),
            "a deep path must not widen the point beyond the panel"
        );
        let pos = visible_label(&compact, "パス全体").unwrap();
        for pressed in [true, false] {
            let _ = draw(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        let expanded = draw(vec![]);
        assert!(visible_label(&expanded, &path_text(&path)).is_some());
    }

    #[test]
    fn dismissed_value_menu_does_not_copy_the_next_snapshot_or_ignore_escape() {
        for native in [1.5, 2.] {
            let ctx = egui::Context::default();
            theme::configure(&ctx, theme::Mode::Melt);
            theme::set_reduce_motion(&ctx, true);
            let make = |n: f64| Tree {
                branches: [(vec![0], vec![Value::Number(n)])].into(),
            };
            let earlier = make(11.);
            let later = make(29.125);
            let mut tick = 0.;
            let mut draw = |tree: &Tree, epoch, events| {
                tick += 0.125;
                let mut raw = egui::RawInput {
                    focused: true,
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(620., 420.))),
                    time: Some(tick),
                    events,
                    ..Default::default()
                };
                raw.viewports
                    .get_mut(&egui::ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(native);
                ctx.run(raw, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        show_tree_snapshot(ui, tree, "value", 250., epoch, 12);
                    });
                })
            };
            let button = |pos, which, pressed| Event::PointerButton {
                pos,
                button: which,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let menu_label = "詳しい値をコピー";
            let open_menu = |draw: &mut dyn FnMut(&Tree, u64, Vec<Event>) -> egui::FullOutput,
                             tree: &Tree,
                             epoch,
                             caption| {
                let ready = draw(tree, epoch, vec![]);
                let value =
                    visible_label(&ready, caption).expect("the expected new value must be painted");
                draw(tree, epoch, vec![Event::PointerMoved(value)]);
                draw(
                    tree,
                    epoch,
                    vec![button(value, PointerButton::Secondary, true)],
                );
                draw(
                    tree,
                    epoch,
                    vec![button(value, PointerButton::Secondary, false)],
                );
                let popup = draw(tree, epoch, vec![]);
                visible_label(&popup, menu_label).expect("the real popup must be open")
            };
            let old = open_menu(&mut draw, &earlier, 1, "11.0000");
            draw(&earlier, 1, vec![Event::PointerMoved(old)]);
            draw(&earlier, 1, vec![button(old, PointerButton::Primary, true)]);
            let released = draw(&later, 2, vec![button(old, PointerButton::Primary, false)]);
            assert!(
                copied(&released).is_empty(),
                "an old menu cannot copy a different result"
            );
            let current = open_menu(&mut draw, &later, 2, "29.1250");
            draw(&later, 2, vec![Event::PointerMoved(current)]);
            draw(
                &later,
                2,
                vec![button(current, PointerButton::Primary, true)],
            );
            let escape = Event::Key {
                key: Key::Escape,
                physical_key: Some(Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            let cancelled = draw(
                &later,
                2,
                vec![button(current, PointerButton::Primary, false), escape],
            );
            assert!(
                copied(&cancelled).is_empty(),
                "Escape must win over release"
            );
            draw(
                &later,
                2,
                vec![Event::Key {
                    key: Key::Escape,
                    physical_key: Some(Key::Escape),
                    pressed: false,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
            );
            let current = open_menu(&mut draw, &later, 2, "29.1250");
            draw(&later, 2, vec![Event::PointerMoved(current)]);
            draw(
                &later,
                2,
                vec![button(current, PointerButton::Primary, true)],
            );
            let clicked = draw(
                &later,
                2,
                vec![button(current, PointerButton::Primary, false)],
            );
            assert_eq!(copied(&clicked), [format!("{:e}", 29.125)]);
        }
    }
}
