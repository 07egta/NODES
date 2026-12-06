//! Read-only, explicit shape inspection. No new geometry work per UI frame.
use crate::theme;
use eframe::egui;
use nodes::kernel_bridge::{BrepValue, tol};
use nodes::model::{Tree, Value};
use solidcraft_geom::brep::{Brep, Curve, Shell, Surface};
use std::fmt::Debug;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

static RUNNING: AtomicBool = AtomicBool::new(false);

pub(super) fn busy() -> bool {
    RUNNING.load(Ordering::Acquire)
}

struct Permit;

impl Drop for Permit {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::Release);
    }
}

#[derive(Clone)]
pub(super) struct Inspection {
    source: Weak<BrepValue>,
    path: Vec<u32>,
    index: usize,
    status: Arc<Mutex<Status>>,
}

#[derive(Clone)]
enum Status {
    Pending,
    Ready(Arc<Report>),
    Failed(String),
}

struct Report {
    topology: Brep,
    uses: Vec<Vec<usize>>,
    declared_tol: Option<f64>,
    chord: f64,
    preview_vertices: usize,
    preview_triangles: usize,
    cached_closed_flag: bool,
    native_closed: Option<bool>,
    missing: Option<Result<Vec<usize>, String>>,
    elapsed_ms: f64,
}

fn incidences(shell: &Shell) -> Vec<usize> {
    let mut counts = vec![0usize; shell.edges.len()];
    for edge_use in shell.faces.iter().flat_map(|f| f.loops.iter().flatten()) {
        if let Some(count) = counts.get_mut(edge_use.edge as usize) {
            *count = count.saturating_add(1);
        }
    }
    counts
}

fn missing_faces(count: usize, triangles: usize, ids: &[u32]) -> Result<Vec<usize>, String> {
    if triangles != ids.len() {
        return Err("三角形と面番号の対応が不完全です。".into());
    }
    let mut present = vec![false; count];
    for &id in ids {
        let Some(slot) = present.get_mut(id as usize) else {
            return Err("面番号が範囲外です。".into());
        };
        *slot = true;
    }
    Ok(present
        .iter()
        .enumerate()
        .filter_map(|(i, found)| (!found).then_some(i))
        .collect())
}

impl Report {
    fn build(source: &BrepValue) -> solidcraft_kernel::Result<Self> {
        let start = Instant::now();
        let body = source.body();
        let (topology, declared_tol) = body.inspection_topology()?;
        let uses = topology.shells.iter().map(incidences).collect();
        let chord = tol::chord(body.size());
        let preview = source.preview();
        let count = body.face_count();
        // Separate reference run; IDs are kernel-global, not shell-local.
        let missing = if count <= 256 && preview.triangles.len() <= 100_000 {
            Some(match body.tessellate(chord) {
                Ok(raw) => missing_faces(count, raw.triangles.len(), &raw.tri_face),
                Err(error) => Err(error.to_string()),
            })
        } else {
            None
        };
        Ok(Self {
            topology,
            uses,
            declared_tol,
            chord,
            preview_vertices: preview.vertices.len(),
            preview_triangles: preview.triangles.len(),
            cached_closed_flag: source.is_closed(),
            native_closed: (!body.is_mesh()).then(|| source.native_is_closed()),
            missing,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }

    fn json(&self) -> serde_json::Result<String> {
        let shells: Vec<_> = self
            .topology
            .shells
            .iter()
            .zip(&self.uses)
            .enumerate()
            .map(|(shell, (data, uses))| {
                serde_json::json!({
                    "shell": shell,
                    "vertices": data.vertices.len(),
                    "edges": data.edges.len(),
                    "faces": data.faces.len(),
                    "edge_use_counts": uses,
                })
            })
            .collect();
        let tessellation = match &self.missing {
            Some(Ok(ids)) => serde_json::json!({
                "state": "reference_checked",
                "missing_kernel_face_indices": ids,
            }),
            Some(Err(reason)) => serde_json::json!({"state": "error", "reason": reason}),
            None => serde_json::json!({"state": "skipped_budget"}),
        };
        serde_json::to_string_pretty(&serde_json::json!({
            "schema": "nodes.brep_inspection.v1",
            "indexing": "zero-based shell-local; reference mesh is kernel-global",
            "structural_validation_only": true,
            "declared_boundary_tolerance_mm": self.declared_tol,
            "reference_chord_policy_mm": self.chord,
            "preview_vertices": self.preview_vertices,
            "preview_triangles": self.preview_triangles,
            "cached_closed_flag": self.cached_closed_flag,
            "elapsed_wall_ms": self.elapsed_ms,
            "shells": shells,
            "tessellation": tessellation,
        }))
    }
}

impl Inspection {
    pub(super) fn start(
        source: &Arc<BrepValue>,
        path: &[u32],
        index: usize,
        ctx: &egui::Context,
    ) -> Option<Self> {
        RUNNING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        let permit = Permit;
        let status = Arc::new(Mutex::new(Status::Pending));
        let worker_status = Arc::clone(&status);
        let value = Arc::clone(source);
        let context = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("nodes-brep-inspector".into())
            .spawn(move || {
                let _permit = permit;
                let result = solidcraft_kernel::guard("B-rep inspector", || Report::build(&value));
                if let Ok(mut slot) = worker_status.lock() {
                    *slot = match result {
                        Ok(report) => Status::Ready(Arc::new(report)),
                        Err(error) => Status::Failed(error.to_string()),
                    };
                }
                context.request_repaint();
            });
        if let Err(error) = spawned
            && let Ok(mut slot) = status.lock()
        {
            *slot = Status::Failed(error.to_string());
        }
        Some(Self {
            source: Arc::downgrade(source),
            path: path.to_vec(),
            index,
            status,
        })
    }

    pub(super) fn matches_tree(&self, tree: &Tree) -> bool {
        matches!(
            tree.branches.get(&self.path).and_then(|items| items.get(self.index)),
            Some(Value::Brep(value)) if self.source.ptr_eq(&Arc::downgrade(value))
        )
    }

    pub(super) fn is_at(&self, path: &[u32], index: usize) -> bool {
        self.path == path && self.index == index
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) {
        let state = self.status.try_lock().ok().map(|state| state.clone());
        match state {
            None | Some(Status::Pending) => {
                ui.spinner();
                ui.label("形状を検査しています…");
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
            Some(Status::Failed(reason)) => {
                ui.colored_label(theme::error(), format!("検査できません: {reason}"));
            }
            Some(Status::Ready(report)) => show_report(ui, &report),
        }
    }
}

// The cached combined flag is the preview's watertightness for a mesh or
// a native closed shell. For an open native shell the combined flag is
// false regardless of the preview, so do not infer its separate status.
fn cached_closure_labels(native_closed: Option<bool>, combined_closed: bool) -> [&'static str; 2] {
    let native = match native_closed {
        Some(true) => "B-repの位相: 閉殻",
        Some(false) => "B-repの位相: 閉殻ではありません",
        None => "B-repの位相: 対象外（メッシュ由来）",
    };
    let preview = match (native_closed, combined_closed) {
        (Some(false), _) => "表示メッシュの水密性: 個別には未判定",
        (_, true) => "表示メッシュの水密性: 水密",
        (_, false) => "表示メッシュの水密性: 水密ではありません",
    };
    [native, preview]
}

fn show_report(ui: &mut egui::Ui, report: &Report) {
    ui.separator();
    ui.label("形状インスペクター（読み取り専用）");
    let shells = &report.topology.shells;
    let (faces, edges, vertices) = shells.iter().fold((0, 0, 0), |(f, e, v), shell| {
        (
            f + shell.faces.len(),
            e + shell.edges.len(),
            v + shell.vertices.len(),
        )
    });
    ui.label(format!(
        "{} シェル / {faces} 面 / {edges} 辺 / {vertices} 頂点",
        shells.len()
    ));
    ui.label(format!(
        "表示メッシュ: {} 頂点 / {} 三角形",
        report.preview_vertices, report.preview_triangles
    ));
    for label in cached_closure_labels(report.native_closed, report.cached_closed_flag) {
        ui.label(label);
    }
    ui.label("構造検査済み。幾何学的な正しさを保証するものではありません。");
    let orphan = report.uses.iter().flatten().filter(|&&n| n == 0).count();
    let boundary = report.uses.iter().flatten().filter(|&&n| n == 1).count();
    let crowded = report.uses.iter().flatten().filter(|&&n| n > 2).count();
    ui.label(format!("境界候補（使用1回）: {boundary} 辺"));
    if orphan > 0 || crowded > 0 {
        ui.colored_label(
            theme::error(),
            format!("要確認: 未使用 {orphan} 辺 / 3回以上使用 {crowded} 辺"),
        );
    }
    match &report.missing {
        Some(Ok(ids)) if !ids.is_empty() => {
            ui.colored_label(
                theme::error(),
                format!("参照テッセレーションで三角形なし: {} 面", ids.len()),
            );
        }
        Some(Ok(_)) => {
            ui.label("参照テッセレーション: 全面に三角形あり");
        }
        Some(Err(error)) => {
            ui.colored_label(theme::error(), format!("参照テッセレーション失敗: {error}"));
        }
        None => {
            ui.label("参照テッセレーション: サイズ上限により未検査");
        }
    }
    ui.collapsing("開発者向け詳細", |ui| {
        ui.label(format!(
            "検査経過時間: {:.3} ms（CPU時間ではない）",
            report.elapsed_ms
        ));
        ui.label(format!("弦誤差の設定値: {:.6e} mm", report.chord));
        if let Some(tol) = report.declared_tol {
            ui.label(format!("インポート宣言境界許容差: {tol:.6e} mm"));
        } else {
            ui.label("インポート宣言境界許容差: なし");
        }
        ui.label("面・辺・頂点はシェル内の番号（0始まり）。ビューポート選択IDとは別です。");
        if let Some(Ok(ids)) = &report.missing {
            ui.collapsing(
                "参照メッシュの欠落面（カーネル全体の面番号）",
                |ui| {
                    paged(ui, "missing", ids);
                },
            );
        }
        if !shells.is_empty() {
            let selected = choose(ui, "shell", "シェル #", shells.len());
            ui.push_id(selected, |ui| {
                show_shell(ui, &shells[selected], &report.uses[selected]);
            });
        }
        if ui.button("診断レポートをJSONでコピー").clicked() {
            match report.json() {
                Ok(text) => ui.ctx().copy_text(text),
                Err(error) => {
                    ui.colored_label(theme::error(), error.to_string());
                }
            }
        }
    });
}

fn choose(ui: &mut egui::Ui, tag: &str, prefix: &str, count: usize) -> usize {
    let id = ui.make_persistent_id(tag);
    let last = count.saturating_sub(1);
    let mut value = ui
        .data_mut(|d| d.get_temp::<usize>(id).unwrap_or_default())
        .min(last);
    ui.add(
        egui::DragValue::new(&mut value)
            .range(0..=last)
            .prefix(prefix),
    );
    ui.data_mut(|d| d.insert_temp(id, value));
    value
}

fn show_shell(ui: &mut egui::Ui, shell: &Shell, uses: &[usize]) {
    ui.collapsing(format!("面 ({})", shell.faces.len()), |ui| {
        if !shell.faces.is_empty() {
            let i = choose(ui, "face", "面 #", shell.faces.len());
            let face = &shell.faces[i];
            ui.push_id(i, |ui| {
                ui.label(format!(
                    "面の方向: {}",
                    if face.forward { "正" } else { "反転" }
                ));
                show_surface(ui, &face.surface);
                if !face.loops.is_empty() {
                    let j = choose(ui, "loop", "境界ループ #", face.loops.len());
                    ui.push_id(j, |ui| paged(ui, "edge_uses", &face.loops[j]));
                }
            });
        }
    });
    ui.collapsing(format!("辺 ({})", shell.edges.len()), |ui| {
        if !shell.edges.is_empty() {
            let i = choose(ui, "edge", "辺 #", shell.edges.len());
            let edge = &shell.edges[i];
            ui.push_id(i, |ui| {
                let count = uses[i];
                let color = if count == 0 || count > 2 {
                    theme::error()
                } else {
                    theme::muted()
                };
                ui.colored_label(color, format!("使用 {count} 回"));
                ui.label(format!(
                    "頂点 #{} → #{}",
                    edge.vertices[0], edge.vertices[1]
                ));
                show_curve(ui, &edge.curve);
            });
        }
    });
    ui.collapsing(format!("頂点 ({})", shell.vertices.len()), |ui| {
        paged(ui, "vertices", &shell.vertices);
    });
}

fn paged<T: Debug>(ui: &mut egui::Ui, tag: &str, values: &[T]) {
    let (start, end) =
        super::page_control(ui, ui.make_persistent_id((tag, "page")), values.len(), 16);
    for (index, value) in values.iter().enumerate().skip(start).take(end - start) {
        ui.monospace(format!("#{index}: {value:?}"));
    }
}

fn spline_axis(ui: &mut egui::Ui, axis: &str, knots: &[f64], count: usize) {
    ui.push_id(axis, |ui| {
        if let Some(degree) = knots.len().checked_sub(count.saturating_add(1))
            && let (Some(lo), Some(hi)) = (knots.get(degree), knots.get(count))
        {
            ui.label(format!(
                "{axis}: 次数 {degree}, パラメータ [{lo:e}, {hi:e}]"
            ));
        }
        ui.collapsing(format!("{axis} ノット ({})", knots.len()), |ui| {
            paged(ui, "knots", knots);
        });
    });
}

fn grid<T: Debug>(ui: &mut egui::Ui, rows: &[Vec<T>]) {
    ui.collapsing("制御点（行を選択）", |ui| {
        if !rows.is_empty() {
            let row = choose(ui, "control_row", "行 #", rows.len());
            ui.push_id(row, |ui| paged(ui, "controls", &rows[row]));
        }
    });
}

fn show_surface(ui: &mut egui::Ui, surface: &Surface) {
    match surface {
        Surface::Spline {
            u_knots,
            v_knots,
            points,
        } => {
            ui.label("B-spline 曲面");
            spline_axis(ui, "U", u_knots, points.len());
            spline_axis(ui, "V", v_knots, points.first().map_or(0, Vec::len));
            grid(ui, points);
        }
        Surface::RationalSpline {
            u_knots,
            v_knots,
            homogeneous,
        } => {
            ui.label("NURBS 曲面（同次座標 xw, yw, zw, w）");
            spline_axis(ui, "U", u_knots, homogeneous.len());
            spline_axis(ui, "V", v_knots, homogeneous.first().map_or(0, Vec::len));
            grid(ui, homogeneous);
        }
        Surface::Plane { .. } | Surface::PlaneThrough { .. } => {
            ui.label("平面（トリム領域とは別の基底曲面）");
        }
        Surface::Cylinder {
            radius,
            angle,
            height,
            ..
        } => {
            ui.label(format!(
                "円筒 · 半径 {radius:e} · 角度 {angle:?} · 高さ {height:?}"
            ));
        }
        Surface::Cone {
            half_angle,
            angle,
            height,
            ..
        } => {
            ui.label(format!(
                "円錐 · 半頂角 {half_angle:e} · 角度 {angle:?} · 高さ {height:?}"
            ));
        }
        Surface::Sphere {
            radius,
            longitude,
            latitude,
            ..
        } => {
            ui.label(format!(
                "球 · 半径 {radius:e} · 経度 {longitude:?} · 緯度 {latitude:?}"
            ));
        }
        Surface::Torus {
            major_radius,
            minor_radius,
            longitude,
            meridian,
            ..
        } => {
            ui.label(format!("トーラス · 半径 {major_radius:e}, {minor_radius:e} · 範囲 {longitude:?}, {meridian:?}"));
        }
        Surface::Revolution { angle, .. } => {
            ui.label(format!("回転曲面 · 角度 {angle:?}"));
        }
        Surface::PlacedRevolution { .. } => {
            ui.label("配置変換された回転曲面");
        }
    }
}

fn show_curve(ui: &mut egui::Ui, curve: &Curve) {
    match curve {
        Curve::Spline { knots, points } => {
            ui.label("B-spline 曲線");
            spline_axis(ui, "T", knots, points.len());
            paged(ui, "controls", points);
        }
        Curve::RationalSpline { knots, homogeneous } => {
            ui.label("NURBS 曲線（同次座標 xw, yw, zw, w）");
            spline_axis(ui, "T", knots, homogeneous.len());
            paged(ui, "controls", homogeneous);
        }
        Curve::Intersection {
            knots,
            points,
            fitting_tolerance,
            faces,
        } => {
            ui.label(format!(
                "交差曲線 · 近似許容差 {fitting_tolerance:e} · 面ヒント {faces:?}"
            ));
            spline_axis(ui, "T", knots, points.len());
            paged(ui, "controls", points);
        }
        Curve::SurfaceIntersection { tolerance, .. } => {
            ui.label(format!("曲面交差曲線 · 許容差 {tolerance:e}"));
        }
        Curve::Line { start, end } => {
            ui.label(format!("直線 {start:?} → {end:?}"));
        }
        Curve::CircleArc { radius, angle, .. } => {
            ui.label(format!("円弧 · 半径 {radius:e} · 角度 {angle:?}"));
        }
        Curve::EllipseArc { radii, angle, .. } => {
            ui.label(format!("楕円弧 · 半径 {radii:?} · 角度 {angle:?}"));
        }
        Curve::Polyline { points } => {
            ui.label("折れ線");
            paged(ui, "points", points);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use solidcraft_geom::brep::{Edge, EdgeUse, Face};

    #[test]
    fn cached_closure_labels_do_not_confuse_native_shells_with_preview() {
        let [native, preview] = cached_closure_labels(Some(true), false);
        assert_eq!(native, "B-repの位相: 閉殻");
        assert_eq!(preview, "表示メッシュの水密性: 水密ではありません");
        assert_eq!(
            cached_closure_labels(Some(false), false)[1],
            "表示メッシュの水密性: 個別には未判定"
        );
        assert_eq!(
            cached_closure_labels(Some(true), true)[1],
            "表示メッシュの水密性: 水密"
        );
        let [native, preview] = cached_closure_labels(None, true);
        assert_eq!(native, "B-repの位相: 対象外（メッシュ由来）");
        assert_eq!(preview, "表示メッシュの水密性: 水密");
    }

    #[test]
    fn inspection_shows_closed_shell_even_when_preview_is_not_watertight() {
        use solidcraft_geom::Vec3;
        use solidcraft_kernel::{box_solid, join_apart};

        let a = box_solid(Vec3::ZERO, Vec3::new(2., 2., 2.)).unwrap();
        let gap = 2_f64.powi(-22);
        let b = box_solid(
            Vec3::new(2. + gap, 2. + gap, 0.),
            Vec3::new(3. + gap, 3. + gap, 2.),
        )
        .unwrap();
        let body = join_apart(&[a, b]).unwrap().unwrap();
        let brep = BrepValue::new(body, &|| false).unwrap();
        let report = Report::build(&brep).unwrap();
        assert_eq!(report.native_closed, Some(true));
        assert!(!report.cached_closed_flag);

        let export: serde_json::Value = serde_json::from_str(&report.json().unwrap()).unwrap();
        assert_eq!(export["schema"].as_str(), Some("nodes.brep_inspection.v1"));
        assert_eq!(export["cached_closed_flag"].as_bool(), Some(false));

        fn visible(shape: &egui::Shape, label: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.text() == label,
                egui::Shape::Vec(shapes) => shapes.iter().any(|shape| visible(shape, label)),
                _ => false,
            }
        }
        let ctx = egui::Context::default();
        let frame = || {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 500.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| show_report(ui, &report));
                },
            )
        };
        frame();
        let output = frame();
        let expected = [
            "B-repの位相: 閉殻",
            "表示メッシュの水密性: 水密ではありません",
        ];
        for label in expected {
            assert!(
                output
                    .shapes
                    .iter()
                    .any(|shape| visible(&shape.shape, label)),
                "{label}"
            );
        }
    }

    #[test]
    fn missing_faces_validate_metadata() {
        assert_eq!(missing_faces(4, 3, &[0, 2, 2]), Ok(vec![1, 3]));
        assert!(missing_faces(2, 1, &[2]).is_err());
        assert!(missing_faces(2, 2, &[0]).is_err());
    }

    #[test]
    fn incidence_counts_seam_uses_and_unreferenced_edges() {
        let edge = Edge {
            vertices: [0, 0],
            curve: Curve::Line {
                start: [0.; 3],
                end: [1., 0., 0.],
            },
        };
        let shell = Shell {
            vertices: vec![[0.; 3]],
            edges: vec![edge.clone(), edge],
            faces: vec![Face {
                loops: vec![vec![
                    EdgeUse {
                        edge: 0,
                        forward: true,
                    },
                    EdgeUse {
                        edge: 0,
                        forward: false,
                    },
                ]],
                surface: Surface::Plane {
                    origin: [0.; 3],
                    u_axis: [1., 0., 0.],
                    v_axis: [0., 1., 0.],
                },
                forward: true,
            }],
        };
        assert_eq!(incidences(&shell), vec![2, 0]);
    }
}
