//! Explicit report on the selected immutable evaluation value.
use eframe::egui;
use nodes::model::{Tree, Value};
use nodes::quality_report::{self, Report, Settings};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static RUNNING: AtomicBool = AtomicBool::new(false);

struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::Release);
    }
}

#[derive(Clone)]
enum State {
    Pending,
    Ready(Arc<Report>),
    Failed(String),
}

#[derive(Clone)]
pub(super) struct Panel {
    source: Value,
    path: Vec<u32>,
    index: usize,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<State>>,
}

pub(super) fn supports(v: &Value) -> bool {
    matches!(v, Value::Mesh(_) | Value::Brep(_) | Value::Solid(_) | Value::Surface(_))
}

pub(super) fn busy() -> bool {
    RUNNING.load(Ordering::Acquire)
}

pub(super) fn settings(ui: &mut egui::Ui, salt: &str) -> Settings {
    let id = ui.make_persistent_id((salt, "quality_settings"));
    let mut settings = ui.data_mut(|d| d.get_temp::<Settings>(id).unwrap_or_default());
    ui.collapsing("品質診断の条件（既定は参考値）", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("造形域 XYZ (mm)");
            for dim in &mut settings.bed_mm {
                ui.add(egui::DragValue::new(dim).range(0.01..=100000.).speed(1.));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("目標肉厚 (mm)");
            ui.add(egui::DragValue::new(&mut settings.min_wall_mm).range(0.001..=1000.));
            ui.label("張り出し角 (°)");
            ui.add(egui::DragValue::new(&mut settings.overhang_deg).range(0. ..=90.));
            ui.label("サンプル数");
            ui.add(egui::DragValue::new(&mut settings.samples).range(1..=512));
        });
    });
    ui.data_mut(|d| d.insert_temp(id, settings));
    settings
}

impl Panel {
    pub(super) fn start(
        value: &Value,
        path: &[u32],
        index: usize,
        settings: Settings,
        context: &egui::Context,
    ) -> Option<Self> {
        RUNNING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()?;
        let permit = Permit;
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(State::Pending));
        let worker_stop = Arc::clone(&stop);
        let worker_state = Arc::clone(&state);
        let source = value.clone();
        let ctx = context.clone();
        let spawned = std::thread::Builder::new()
            .name("nodes-quality-report".into())
            .spawn(move || {
                let _permit = permit;
                let start = Instant::now();
                let stop = || {
                    worker_stop.load(Ordering::Acquire)
                        || start.elapsed() >= Duration::from_secs(10)
                };
                let result = quality_report::inspect(&source, settings, &stop);
                if let Ok(mut slot) = worker_state.lock() {
                    *slot = match result {
                        Ok(r) => State::Ready(Arc::new(r)),
                        Err(e) => State::Failed(e),
                    };
                }
                ctx.request_repaint();
            });
        if let Err(e) = spawned
            && let Ok(mut slot) = state.lock()
        {
            *slot = State::Failed(e.to_string());
        }
        Some(Self {
            source: value.clone(),
            path: path.to_vec(),
            index,
            stop,
            state,
        })
    }

    pub(super) fn matches_tree(&self, tree: &Tree) -> bool {
        let v = tree.branches.get(&self.path).and_then(|items| items.get(self.index));
        match (&self.source, v) {
            (Value::Mesh(a), Some(Value::Mesh(b))) => Arc::ptr_eq(a, b),
            (Value::Brep(a), Some(Value::Brep(b))) => Arc::ptr_eq(a, b),
            (Value::Solid(a), Some(Value::Solid(b))) => Arc::ptr_eq(a, b),
            (Value::Surface(a), Some(Value::Surface(b))) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub(super) fn is_at(&self, path: &[u32], index: usize) -> bool {
        self.path == path && self.index == index
    }

    pub(super) fn cancel(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub(super) fn show(&self, ui: &mut egui::Ui) {
        let state = self.state.try_lock().ok().map(|s| s.clone());
        match state {
            None | Some(State::Pending) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("品質診断中（協調停止・10 秒予算）");
                    if ui.button("中断").clicked() {
                        self.cancel();
                    }
                });
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
            Some(State::Failed(e)) => {
                ui.label(format!("品質診断失敗: {e}"));
            }
            Some(State::Ready(r)) => {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("日本語テキストをコピー").clicked() {
                        ui.ctx().copy_text(r.to_text());
                    }
                    if ui.button("JSON をコピー").clicked()
                        && let Ok(text) = r.to_json()
                    {
                        ui.ctx().copy_text(text);
                    }
                });
                ui.label(r.to_text());
            }
        }
    }
}
