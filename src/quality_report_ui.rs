//! Explicit report on the selected immutable evaluation value.
use eframe::egui;
use nodes::kernel_bridge::BrepValue;
use nodes::model::{Mesh, Tree, Value};
use nodes::quality_report::{self, Report, Settings};
use nodes::surface_kernel::{ClosedSolid, SurfaceValue};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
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
enum Identity {
    Mesh(Weak<Mesh>),
    Brep(Weak<BrepValue>),
    Solid(Weak<ClosedSolid>),
    Surface(Weak<SurfaceValue>),
}

impl Identity {
    fn new(value: &Value) -> Option<Self> {
        match value {
            Value::Mesh(v) => Some(Self::Mesh(Arc::downgrade(v))),
            Value::Brep(v) => Some(Self::Brep(Arc::downgrade(v))),
            Value::Solid(v) => Some(Self::Solid(Arc::downgrade(v))),
            Value::Surface(v) => Some(Self::Surface(Arc::downgrade(v))),
            _ => None,
        }
    }

    fn matches(&self, value: Option<&Value>) -> bool {
        match (self, value) {
            (Self::Mesh(a), Some(Value::Mesh(b))) => a.ptr_eq(&Arc::downgrade(b)),
            (Self::Brep(a), Some(Value::Brep(b))) => a.ptr_eq(&Arc::downgrade(b)),
            (Self::Solid(a), Some(Value::Solid(b))) => a.ptr_eq(&Arc::downgrade(b)),
            (Self::Surface(a), Some(Value::Surface(b))) => a.ptr_eq(&Arc::downgrade(b)),
            _ => false,
        }
    }
}

#[derive(Clone)]
pub(super) struct Panel {
    source: Identity,
    path: Vec<u32>,
    index: usize,
    stop: Arc<AtomicBool>,
    state: Arc<Mutex<State>>,
}

pub(super) fn supports(v: &Value) -> bool {
    matches!(
        v,
        Value::Mesh(_) | Value::Brep(_) | Value::Solid(_) | Value::Surface(_)
    )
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
        let identity = Identity::new(value)?;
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
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    quality_report::inspect(&source, settings, &stop)
                }));
                if let Ok(mut slot) = worker_state.lock() {
                    *slot = match result {
                        Ok(Ok(r)) => State::Ready(Arc::new(r)),
                        Ok(Err(e)) => State::Failed(e),
                        Err(_) => State::Failed("品質診断で内部エラーが発生しました。".into()),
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
            source: identity,
            path: path.to_vec(),
            index,
            stop,
            state,
        })
    }

    #[cfg(test)]
    pub(super) fn pending_for_test(value: &Value, path: &[u32]) -> (Self, Arc<AtomicBool>) {
        let stop = Arc::new(AtomicBool::new(false));
        (
            Self {
                source: Identity::new(value).unwrap(),
                path: path.to_vec(),
                index: 0,
                stop: Arc::clone(&stop),
                state: Arc::new(Mutex::new(State::Pending)),
            },
            stop,
        )
    }

    pub(super) fn matches_tree(&self, tree: &Tree) -> bool {
        let v = tree
            .branches
            .get(&self.path)
            .and_then(|items| items.get(self.index));
        self.source.matches(v)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_report_cannot_match_replaced_geometry() {
        let original = Value::Mesh(Arc::new(Mesh::default()));
        let replaced = Value::Mesh(Arc::new(Mesh::default()));
        let identity = Identity::new(&original).unwrap();
        assert!(identity.matches(Some(&original)));
        assert!(identity.matches(Some(&original.clone())));
        assert!(!identity.matches(Some(&replaced)));
        assert!(!identity.matches(None));
        drop(original);
        assert!(!identity.matches(Some(&replaced)));
    }
}
