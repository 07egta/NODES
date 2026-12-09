//! Non-destructive direct manipulation. The draft is transient: only Apply or
//! an unambiguous primary release yields a graph edit, using existing nodes.
use super::{Camera, V3};
use eframe::egui::{self, Color32, Pos2, Rect, Response, Stroke, Vec2};
use nodes::model::{DataType, Graph, NodeId, NodeKind, Tree, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Move,
    Rotate,
    Scale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Constraint {
    X,
    Y,
    Z,
    Xy,
    Yz,
    Zx,
    All,
}

impl Constraint {
    fn axes(self) -> &'static [usize] {
        match self {
            Self::X => &[0],
            Self::Y => &[1],
            Self::Z => &[2],
            Self::Xy => &[0, 1],
            Self::Yz => &[1, 2],
            Self::Zx => &[2, 0],
            Self::All => &[0, 1, 2],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Xy => "XY",
            Self::Yz => "YZ",
            Self::Zx => "ZX",
            Self::All => "均等",
        }
    }
}

fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}

fn mul(a: V3, s: f64) -> V3 {
    a.map(|v| v * s)
}

fn rotate(mut p: V3, axis: usize, degrees: f64) -> V3 {
    let (s, c) = degrees.to_radians().sin_cos();
    let j = (axis + 1) % 3;
    let k = (axis + 2) % 3;
    (p[j], p[k]) = (c * p[j] - s * p[k], s * p[j] + c * p[k]);
    p
}

fn to_world(mut p: V3, angles: V3) -> V3 {
    for (axis, angle) in angles.into_iter().enumerate() {
        p = rotate(p, axis, angle);
    }
    p
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Move(V3),
    Rotate(usize, f64),
    Scale(V3),
}

impl Step {
    fn kind(self) -> NodeKind {
        match self {
            Self::Move(_) => NodeKind::Move,
            Self::Rotate(..) => NodeKind::Rotate,
            Self::Scale(_) => NodeKind::ScaleXyz,
        }
    }

    fn params(self) -> Vec<(&'static str, f64)> {
        match self {
            Self::Move([x, y, z]) => vec![("x", x), ("y", y), ("z", z)],
            Self::Rotate(axis, angle) => vec![("axis", axis as f64), ("angle", angle)],
            Self::Scale([x, y, z]) => vec![("sx", x), ("sy", y), ("sz", z)],
        }
    }

    fn point(self, p: V3) -> V3 {
        match self {
            Self::Move(d) => add(p, d),
            Self::Rotate(axis, angle) => rotate(p, axis, angle),
            Self::Scale(f) => std::array::from_fn(|i| p[i] * f[i]),
        }
    }
}

#[derive(Clone, Copy)]
struct Operation {
    mode: Mode,
    constraint: Constraint,
    pivot: V3,
    angles: V3,
    amount: V3,
}

impl Operation {
    fn identity(self) -> V3 {
        [if self.mode == Mode::Scale { 1. } else { 0. }; 3]
    }

    fn plan(self) -> Result<Vec<Step>, String> {
        if !self
            .pivot
            .into_iter()
            .chain(self.angles)
            .chain(self.amount)
            .all(f64::is_finite)
        {
            return Err("有限な数値を入力してください。".into());
        }
        if self.angles.iter().any(|angle| angle.abs() > 3600.) {
            return Err("ローカル軸の角度は ±3600° 以内にしてください。".into());
        }
        let axes = self.constraint.axes();
        let identity = self.identity();
        let mut amount = identity;
        for &i in axes {
            amount[i] = self.amount[i];
        }
        if self.mode == Mode::Scale && self.constraint == Constraint::All {
            amount = [amount[0]; 3];
        }
        if amount == identity {
            return Ok(Vec::new());
        }
        let mut steps = Vec::new();
        if self.mode == Mode::Move {
            steps.push(Step::Move(to_world(amount, self.angles)));
        } else {
            if self.mode == Mode::Rotate && axes.len() != 1 {
                return Err("回転軸を1つ選んでください。".into());
            }
            if self.pivot != [0.; 3] {
                steps.push(Step::Move(mul(self.pivot, -1.)));
            }
            let oriented =
                self.mode == Mode::Rotate || amount[0] != amount[1] || amount[1] != amount[2];
            if oriented {
                for (axis, angle) in self.angles.into_iter().enumerate().rev() {
                    if angle != 0. {
                        steps.push(Step::Rotate(axis, -angle));
                    }
                }
            }
            if self.mode == Mode::Rotate {
                steps.push(Step::Rotate(axes[0], amount[axes[0]]));
            } else {
                steps.push(Step::Scale(amount));
            }
            if oriented {
                for (axis, angle) in self.angles.into_iter().enumerate() {
                    if angle != 0. {
                        steps.push(Step::Rotate(axis, angle));
                    }
                }
            }
            if self.pivot != [0.; 3] {
                steps.push(Step::Move(self.pivot));
            }
        }
        for step in &steps {
            for (key, value) in step.params() {
                let spec = step
                    .kind()
                    .spec()
                    .inputs
                    .iter()
                    .find(|s| s.key == key)
                    .ok_or("変換ノードの入力が見つかりません。")?;
                if !value.is_finite() || value < spec.min || value > spec.max {
                    return Err(format!("{} が変換ノードの範囲外です。", spec.label));
                }
            }
        }
        Ok(steps)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Key {
    pub id: NodeId,
    pub revision: u64,
}

fn source(graph: &Graph, id: NodeId) -> Option<(NodeId, bool)> {
    let selected = graph.node(id)?;
    if selected.off {
        return None;
    }
    let terminal = selected.kind == NodeKind::Output;
    let upstream = if terminal {
        if selected.baked.is_some()
            || graph.nodes.iter().any(|n| {
                n.inputs.values().any(|&v| v == id)
                    || n.baked
                        .as_ref()
                        .is_some_and(|b| b.inputs.values().any(|&v| v == id))
            })
        {
            return None;
        }
        *selected.inputs.get("geometry")?
    } else {
        id
    };
    let n = graph.node(upstream)?;
    (!n.off && DataType::Geometry.accepts(n.kind.spec().output)).then_some((upstream, terminal))
}

struct Target {
    min: V3,
    max: V3,
    // Bounded sampled wire preview, never the exact geometry or evaluator state.
    wires: Vec<[V3; 2]>,
}

const MAX_PREVIEW_WIRES: usize = 384;

impl Target {
    fn from_tree(key: Key, graph: &Graph, tree: &Tree) -> Option<Self> {
        source(graph, key.id)?;
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        let mut wires = Vec::new();
        for value in tree.branches.values().flatten() {
            let points: &[V3] = match value {
                Value::Point(p) => std::slice::from_ref(p),
                Value::Curve(c) => &c.points,
                Value::Mesh(m) => &m.vertices,
                _ => return None,
            };
            for p in points {
                for (i, &value) in p.iter().enumerate() {
                    if !value.is_finite() {
                        return None;
                    }
                    min[i] = min[i].min(value);
                    max[i] = max[i].max(value);
                }
            }
            let remaining = MAX_PREVIEW_WIRES - wires.len();
            if remaining == 0 {
                continue;
            }
            match value {
                Value::Point(p) => wires.push([*p, *p]),
                Value::Curve(c) => {
                    let stride = c.points.len().div_ceil(remaining).max(1);
                    for pair in c.points.windows(2).step_by(stride).take(remaining) {
                        wires.push([pair[0], pair[1]]);
                    }
                }
                Value::Mesh(m) if remaining >= 3 => {
                    let count = remaining / 3;
                    let stride = m.triangles.len().div_ceil(count).max(1);
                    for tri in m.triangles.iter().step_by(stride).take(count) {
                        let [a, b, c] = tri.map(|i| m.vertices.get(i as usize));
                        if let (Some(a), Some(b), Some(c)) = (a, b, c) {
                            wires.extend([[*a, *b], [*b, *c], [*c, *a]]);
                        }
                    }
                }
                _ => {}
            }
        }
        min.into_iter().chain(max).all(f64::is_finite).then_some(Self {
            min, max, wires,
        })
    }

    fn center(&self) -> V3 {
        std::array::from_fn(|i| self.min[i] * 0.5 + self.max[i] * 0.5)
    }
}

pub(crate) struct Commit {
    pub key: Key,
    steps: Vec<Step>,
}

impl Commit {
    /// Append-only transaction; terminal Output is rewired only after every
    /// new node and connection succeeded. A failure restores node IDs as well.
    pub(crate) fn apply(self, graph: &mut Graph) -> Result<Option<NodeId>, String> {
        if self.steps.is_empty() {
            return Ok(None);
        }
        let (upstream, terminal) = source(graph, self.key.id)
            .ok_or("選択中の形状を変換できません。")?;
        let at = graph.node(upstream).ok_or("接続元がありません。")?.position;
        let len = graph.nodes.len();
        let next = graph.next_id;
        let result = (|| {
            let mut previous = upstream;
            for (index, step) in self.steps.into_iter().enumerate() {
                let id = graph.add(step.kind(), [at[0] + 250. * (index + 1) as f32, at[1] + 80.])?;
                let node = graph.node_mut(id).ok_or("変換ノードがありません。")?;
                for (key, value) in step.params() {
                    node.params.insert(key.into(), value);
                }
                // Intermediate nodes should not flood the "visible nodes" preview.
                node.preview = false;
                graph.connect(previous, id, "geometry")?;
                previous = id;
            }
            if terminal {
                graph.connect(previous, self.key.id, "geometry")?;
                Ok(Some(self.key.id))
            } else {
                graph.node_mut(previous).ok_or("変換ノードがありません。")?.preview = true;
                Ok(Some(previous))
            }
        })();
        if result.is_err() {
            graph.nodes.truncate(len);
            graph.next_id = next;
        }
        result
    }
}

// Screen-space Jacobian at the pivot. Freeze it for the whole gesture; a
// camera/target change cancels rather than silently changing the drag scale.
#[derive(Clone, Copy)]
struct Screen {
    origin: Pos2,
    axes: [Vec2; 3],
    length: f64,
}

impl Screen {
    fn new(camera: Camera, pivot: V3) -> Option<Self> {
        let length = 60. / camera.scale_at(pivot);
        let origin = camera.project(pivot);
        let axes = std::array::from_fn(|i| {
            // A small probe approximates the local perspective derivative.
            let mut p = pivot;
            p[i] += length * 0.01;
            (camera.project(p) - origin) * 100.
        });
        (origin.x.is_finite() && origin.y.is_finite() && length.is_finite() && length > 0.
            && axes.iter().all(|a| a.x.is_finite() && a.y.is_finite()))
            .then_some(Self { origin, axes, length })
    }

    fn oriented(mut self, angles: V3) -> Self {
        let world = self.axes;
        self.axes = std::array::from_fn(|i| {
            let mut v = [0.; 3];
            v[i] = 1.;
            let v = to_world(v, angles);
            world[0] * v[0] as f32 + world[1] * v[1] as f32 + world[2] * v[2] as f32
        });
        self
    }

    fn handle(self, c: Constraint) -> Vec2 {
        match c.axes() {
            [i] => self.axes[*i],
            [i, j] => (self.axes[*i] + self.axes[*j]) * 0.4,
            _ => Vec2::new(42., -42.),
        }
    }

    fn pair(self, d: Vec2, i: usize, j: usize) -> Option<[f64; 2]> {
        let a = self.axes[i];
        let b = self.axes[j];
        let det = a.x * b.y - a.y * b.x;
        // Near edge-on constraints are intentionally disabled.
        if det.abs() < 100. || det.abs() < 0.05 * a.length() * b.length() {
            return None;
        }
        let x = (d.x * b.y - d.y * b.x) / det;
        let y = (a.x * d.y - a.y * d.x) / det;
        Some([f64::from(x), f64::from(y)])
    }

    fn ring_angle(self, p: Pos2, axis: usize) -> Option<(f64, f64)> {
        let [x, y] = self.pair(p - self.origin, (axis + 1) % 3, (axis + 2) % 3)?;
        let radius = x.hypot(y);
        (radius > 0.1).then_some((y.atan2(x), radius))
    }

    fn hit(self, p: Pos2, mode: Mode, c: Constraint) -> bool {
        if mode == Mode::Rotate {
            return self.ring_angle(p, c.axes()[0]).is_some_and(|(_, r)| (r - 1.).abs() < 0.18);
        }
        let h = self.handle(c);
        let valid = match c.axes() {
            [i] => self.axes[*i].length() >= 12.,
            [i, j] => self.pair(Vec2::ZERO, *i, *j).is_some(),
            _ => true,
        };
        valid && h.length() >= 12. && p.distance(self.origin + h) <= 11.
    }

    fn delta(self, d: Vec2, c: Constraint, mode: Mode) -> Option<V3> {
        let mut v = [0.; 3];
        match c.axes() {
            [i] => {
                let a = self.axes[*i];
                if a.length() < 12. {
                    return None;
                }
                v[*i] = f64::from(d.dot(a) / a.length_sq());
            }
            [i, j] => {
                let [x, y] = self.pair(d, *i, *j)?;
                v[*i] = x;
                v[*j] = y;
            }
            _ => {
                let h = self.handle(c);
                v = [f64::from(d.dot(h) / h.length_sq()); 3];
            }
        }
        if mode == Mode::Move {
            v = mul(v, self.length);
        } else {
            v = v.map(|x| (1. + x).clamp(0.01, 100.));
        }
        v.into_iter().all(f64::is_finite).then_some(v)
    }
}

struct Drag {
    camera: Camera,
    screen: Screen,
    start: Pos2,
    last_angle: f64,
    accumulated: f64,
    moved: bool,
}

pub(crate) struct Gumball {
    enabled: bool,
    key: Option<Key>,
    target: Option<Target>,
    mode: Mode,
    constraint: Constraint,
    local: bool,
    angles: V3,
    custom_pivot: bool,
    pivot: V3,
    amount: V3,
    drag: Option<Drag>,
    capture: bool,
    pending: Option<Commit>,
    error: Option<String>,
}

impl Default for Gumball {
    fn default() -> Self {
        Self {
            enabled: false,
            key: None,
            target: None,
            mode: Mode::Move,
            constraint: Constraint::X,
            local: false,
            angles: [0.; 3],
            custom_pivot: false,
            pivot: [0.; 3],
            amount: [0.; 3],
            drag: None,
            capture: false,
            pending: None,
            error: None,
        }
    }
}

impl Gumball {
    pub(crate) fn toggle(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.enabled, "Gumball");
    }

    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(crate) fn suspend(&mut self) {
        self.cancel();
        self.key = None;
        self.target = None;
        self.capture = false;
    }

    fn reset_amount(&mut self) {
        self.amount = [if self.mode == Mode::Scale { 1. } else { 0. }; 3];
    }

    fn cancel(&mut self) {
        self.drag = None;
        self.pending = None;
        self.reset_amount();
    }

    pub(crate) fn sync(&mut self, candidate: Option<(Key, &Graph, &Tree)>) {
        let candidate = candidate.filter(|_| self.enabled);
        let key = candidate.map(|(key, _, _)| key);
        if self.key != key {
            let same_node = self.key.zip(key).is_some_and(|(a, b)| a.id == b.id);
            self.cancel();
            self.error = None;
            self.key = key;
            self.target = candidate.and_then(|(key, graph, tree)| Target::from_tree(key, graph, tree));
            if !same_node || self.target.is_none() {
                self.custom_pivot = false;
            }
            if !self.custom_pivot && let Some(target) = &self.target {
                self.pivot = target.center();
            }
        }
    }

    fn operation(&self) -> Option<Operation> {
        self.target.as_ref().map(|target| Operation {
            mode: self.mode,
            constraint: self.constraint,
            pivot: if self.custom_pivot { self.pivot } else { target.center() },
            angles: if self.local { self.angles } else { [0.; 3] },
            amount: self.amount,
        })
    }

    fn apply_draft(&mut self) {
        let Some(operation) = self.operation() else { return };
        match operation.plan() {
            Ok(steps) => {
                self.error = None;
                if let Some(key) = self.key {
                    self.pending = Some(Commit { key, steps });
                }
                self.reset_amount();
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub(crate) fn take_commit(&mut self) -> Option<Commit> {
        self.pending.take()
    }

    pub(crate) fn controls(&mut self, ui: &mut egui::Ui) {
        if !self.enabled {
            return;
        }
        if self.target.is_none() {
            ui.small("表示中の点・曲線・メッシュのノードを1つ選択してください。");
            return;
        }
        ui.small("黄色のハンドル・リングをドラッグ。視線と重なる軸は数値入力で操作。");
        ui.add_enabled_ui(!self.capture, |ui| {
            let previous = (self.mode, self.constraint, self.local);
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.mode, Mode::Move, "移動");
                ui.selectable_value(&mut self.mode, Mode::Rotate, "回転");
                ui.selectable_value(&mut self.mode, Mode::Scale, "伸縮");
                ui.checkbox(&mut self.local, "ローカル");
            });
            if self.mode == Mode::Rotate && self.constraint.axes().len() != 1
                || self.mode != Mode::Scale && self.constraint == Constraint::All
            {
                self.constraint = Constraint::X;
            }
            ui.horizontal_wrapped(|ui| {
                for c in [Constraint::X, Constraint::Y, Constraint::Z, Constraint::Xy, Constraint::Yz, Constraint::Zx, Constraint::All] {
                    if (self.mode != Mode::Rotate || c.axes().len() == 1)
                        && (self.mode == Mode::Scale || c != Constraint::All)
                    {
                        ui.selectable_value(&mut self.constraint, c, c.label());
                    }
                }
            });
            if previous != (self.mode, self.constraint, self.local) {
                self.reset_amount();
                self.error = None;
            }
            ui.collapsing("座標系・ピボット", |ui| {
                if self.local {
                    ui.small("ローカル軸の向き（ワールド X → Y → Z 回転・度）");
                    ui.horizontal_wrapped(|ui| {
                        for (i, label) in ["X ", "Y ", "Z "].into_iter().enumerate() {
                            ui.add(egui::DragValue::new(&mut self.angles[i]).prefix(label).speed(0.5));
                        }
                    });
                }
                ui.checkbox(&mut self.custom_pivot, "任意のピボット（既定：形状の外接中心）");
                if self.custom_pivot {
                    ui.horizontal_wrapped(|ui| {
                        for (i, label) in ["X ", "Y ", "Z "].into_iter().enumerate() {
                            ui.add(egui::DragValue::new(&mut self.pivot[i]).prefix(label).speed(0.5));
                        }
                    });
                }
            });
            ui.horizontal_wrapped(|ui| {
                let axes = if self.constraint == Constraint::All { &[0][..] } else { self.constraint.axes() };
                for &i in axes {
                    let suffix = match self.mode { Mode::Move => " mm", Mode::Rotate => "°", Mode::Scale => "×" };
                    ui.add(egui::DragValue::new(&mut self.amount[i]).prefix(["X ", "Y ", "Z "][i])
                        .suffix(suffix).speed(if self.mode == Mode::Scale { 0.01 } else { 0.5 }));
                }
                if ui.small_button("適用").clicked() {
                    self.apply_draft();
                }
                if ui.small_button("取消").clicked() {
                    self.cancel();
                    self.error = None;
                }
            });
        });
        if let Some(error) = &self.error {
            ui.small(error);
        }
    }

    fn screen(&self, camera: Camera) -> Option<Screen> {
        let operation = self.operation()?;
        Screen::new(camera, operation.pivot).map(|s| s.oriented(operation.angles))
    }

    /// Returns true from handle press through release, even after cancellation.
    /// It never edits the graph, and uses the release event rather than hover.
    pub(super) fn interact(
        &mut self,
        ui: &egui::Ui,
        response: &Response,
        camera: Camera,
        allowed: bool,
    ) -> bool {
        if self.target.is_none() && !self.capture {
            return false;
        }
        let (down, focused, escape, press, release) = ui.input(|i| {
            let mut press = None;
            let mut release = None;
            let mut focused = i.focused;
            for e in &i.events {
                match e {
                    egui::Event::WindowFocused(false) => focused = false,
                    egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                } => press = Some(*pos),
                    egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } => release = Some(*pos),
                    _ => {}
                }
            }
            (i.pointer.primary_down(), focused, i.key_pressed(egui::Key::Escape), press, release)
        });
        let transform = ui.ctx().layer_transform_from_global(response.layer_id);
        let local = |p| transform.map_or(p, |t| t * p);
        let captured = self.capture;
        if !allowed
            || !focused
            || escape
            || self.drag.as_ref().is_some_and(|d| d.camera != camera)
        {
            if self.capture || escape {
                self.cancel();
                self.error = None;
            }
        } else if !self.capture && down && release.is_none()
            && let Some(start) = press.map(local)
            && response.is_pointer_button_down_on()
            && response.rect.contains(start)
            && let Some(screen) = self.screen(camera)
            && response.rect.expand(4.).contains(screen.origin)
            && screen.hit(start, self.mode, self.constraint)
        {
            self.reset_amount();
            self.error = None;
            self.capture = true;
            self.drag = Some(Drag {
                camera, screen, start,
                last_angle: screen.ring_angle(start, self.constraint.axes()[0]).map_or(0., |(a, _)| a),
                accumulated: 0.,
                moved: false,
            });
        }
        if let Some(drag) = &mut self.drag {
            let pointer = release.map(local).or_else(|| response.interact_pointer_pos());
            if let Some(p) = pointer {
                drag.moved |= p.distance(drag.start) >= 2.;
                if self.mode == Mode::Rotate {
                    let axis = self.constraint.axes()[0];
                    if let Some((angle, _)) = drag.screen.ring_angle(p, axis) {
                        let diff = angle - drag.last_angle;
                        drag.accumulated += diff.sin().atan2(diff.cos()).to_degrees();
                        drag.last_angle = angle;
                        self.amount[axis] = drag.accumulated;
                    }
                } else if let Some(amount) = drag.screen.delta(p - drag.start, self.constraint, self.mode) {
                    self.amount = amount;
                }
            }
            if !down {
                let commit = release.is_some() && press.is_none() && drag.moved;
                self.drag = None;
                if commit {
                    self.apply_draft();
                } else {
                    self.cancel();
                }
            }
        }
        if !down {
            self.capture = false;
        }
        captured || self.capture
    }

    pub(super) fn paint(&self, painter: &egui::Painter, camera: Camera, rect: Rect) {
        let Some(screen) = self.screen(camera) else { return };
        if !rect.expand(4.).contains(screen.origin) {
            return;
        }
        let colors = [Color32::from_rgb(225, 85, 85), Color32::from_rgb(75, 185, 110), Color32::from_rgb(85, 145, 240)];
        for (i, color) in colors.into_iter().enumerate() {
            let end = screen.origin + screen.axes[i];
            painter.line_segment([screen.origin, end], Stroke::new(1.5, color));
            painter.text(end, egui::Align2::CENTER_CENTER, ["X", "Y", "Z"][i], egui::FontId::proportional(12.), color);
        }
        let color = Color32::from_rgb(235, 175, 75);
        if self.mode == Mode::Rotate {
            let axis = self.constraint.axes()[0];
            let a = screen.axes[(axis + 1) % 3];
            let b = screen.axes[(axis + 2) % 3];
            if screen.pair(Vec2::ZERO, (axis + 1) % 3, (axis + 2) % 3).is_some() {
                let ring = (0..=48).map(|i| {
                    let t = i as f32 * std::f32::consts::TAU / 48.;
                    screen.origin + a * t.cos() + b * t.sin()
                }).collect();
                painter.add(egui::Shape::line(ring, Stroke::new(2., color)));
            }
        } else {
            let h = screen.handle(self.constraint);
            painter.line_segment([screen.origin, screen.origin + h], Stroke::new(2., color));
            painter.circle_filled(screen.origin + h, 6., color);
        }
        painter.circle_stroke(screen.origin, 4., Stroke::new(1.5, color));
        if let Some(target) = &self.target
            && let Some(operation) = self.operation()
            && let Ok(steps) = operation.plan()
            && !steps.is_empty()
        {
            let project = |p| camera.project(steps.iter().fold(p, |p, step| step.point(p)));
            for &[a, b] in &target.wires {
                let a = project(a);
                let b = project(b);
                if [a.x, a.y, b.x, b.y].into_iter().all(f32::is_finite) {
                    if a == b {
                        painter.circle_stroke(a, 4., Stroke::new(1.5, color));
                    } else {
                        painter.line_segment([a, b], Stroke::new(1., color));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: V3, b: V3) {
        for (x, y) in a.into_iter().zip(b) {
            assert!((x - y).abs() < 1e-9, "{a:?} != {b:?}");
        }
    }

    fn point(op: Operation, p: V3) -> V3 {
        op.plan().unwrap().iter().fold(p, |p, s| s.point(p))
    }

    #[test]
    fn axis_and_plane_respect_local_frame() {
        let mut op = Operation { mode: Mode::Move, constraint: Constraint::Xy,
            pivot: [0.; 3], angles: [0., 0., 90.], amount: [3., 4., 99.] };
        near(point(op, [1., 2., 3.]), [-3., 5., 3.]);
        op.constraint = Constraint::X;
        near(point(op, [1., 2., 3.]), [1., 5., 3.]);
    }

    #[test]
    fn rotation_and_scaling_preserve_pivot() {
        let mut op = Operation { mode: Mode::Rotate, constraint: Constraint::Z,
            pivot: [10., 20., 30.], angles: [0.; 3], amount: [0., 0., 90.] };
        near(point(op, [11., 20., 30.]), [10., 21., 30.]);
        near(point(op, op.pivot), op.pivot);
        op.mode = Mode::Scale;
        op.constraint = Constraint::X;
        op.amount = [2., 1., 1.];
        op.angles = [0., 0., 90.];
        near(point(op, [10., 21., 30.]), [10., 22., 30.]);
        near(point(op, op.pivot), op.pivot);
    }

    #[test]
    fn invalid_inputs_and_identity() {
        let mut op = Operation { mode: Mode::Scale, constraint: Constraint::All,
            pivot: [0.; 3], angles: [0.; 3], amount: [1.; 3] };
        assert!(op.plan().unwrap().is_empty());
        op.amount[0] = 0.;
        assert!(op.plan().is_err());
        op.amount[0] = f64::NAN;
        assert!(op.plan().is_err());
    }

    #[test]
    fn commit_keeps_upstream_and_other_wires() {
        let mut graph = Graph::default();
        let p = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let out = graph.add(NodeKind::Output, [250., 0.]).unwrap();
        let other = graph.add(NodeKind::Output, [250., 200.]).unwrap();
        graph.connect(p, out, "geometry").unwrap();
        graph.connect(p, other, "geometry").unwrap();
        let original = graph.node(p).unwrap().clone();
        let key = Key { id: out, revision: 1 };
        let commit = Commit { key, steps: vec![Step::Move([2., 3., 4.])] };
        assert_eq!(commit.apply(&mut graph).unwrap(), Some(out));
        assert_eq!(graph.node(p), Some(&original));
        assert_eq!(graph.node(other).unwrap().inputs["geometry"], p);
        let transformed = graph.node(out).unwrap().inputs["geometry"];
        assert_eq!(graph.node(transformed).unwrap().inputs["geometry"], p);
        let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let tree = evaluation.outputs[&out].as_ref().unwrap();
        let Value::Point(value) = &tree.branches.values().next().unwrap()[0] else {
            panic!("expected point");
        };
        let old = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let Value::Point(before) = &old.outputs[&p].as_ref().unwrap().branches.values().next().unwrap()[0] else {
            panic!("expected source point");
        };
        near(*value, add(*before, [2., 3., 4.]));
    }

    #[test]
    fn failed_append_restores_ids_and_graph() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        graph.next_id = u64::MAX - 1;
        let before = graph.clone();
        let commit = Commit { key: Key { id, revision: 1 },
            steps: vec![Step::Move([1., 0., 0.]), Step::Move([0., 1., 0.])] };
        assert!(commit.apply(&mut graph).is_err());
        assert_eq!(graph, before);
    }

    #[test]
    fn local_rotation_chain_matches_engine_and_leaves_original_branch() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let node = graph.node_mut(id).unwrap();
        node.params.insert("x".into(), 11.);
        node.params.insert("y".into(), 20.);
        node.params.insert("z".into(), 30.);
        let original = node.clone();
        let op = Operation {
            mode: Mode::Rotate,
            constraint: Constraint::X,
            pivot: [10., 20., 30.],
            angles: [0., 0., 90.],
            amount: [90., 0., 0.],
        };
        let commit = Commit {
            key: Key { id, revision: 1 },
            steps: op.plan().unwrap(),
        };
        let transformed = commit.apply(&mut graph).unwrap().unwrap();
        assert_eq!(graph.node(id), Some(&original));
        assert!(graph.node(transformed).unwrap().preview);
        assert!(graph.nodes.iter().filter(|n| n.id != id && n.id != transformed).all(|n| !n.preview));
        let eval = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
        let Value::Point(p) = &eval.outputs[&transformed].as_ref().unwrap().branches.values().next().unwrap()[0] else {
            panic!("expected point");
        };
        near(*p, [10., 20., 29.]);
    }

    #[test]
    fn mixed_or_non_geometric_targets_are_rejected() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let key = Key { id, revision: 1 };
        let tree = Tree {
            branches: std::collections::BTreeMap::from([(vec![0], vec![Value::Point([0.; 3]), Value::Number(3.)])]),
        };
        assert!(Target::from_tree(key, &graph, &tree).is_none());
    }

    struct GestureFixture {
        ctx: egui::Context,
        view: super::super::Viewport,
        graph: Graph,
        items: Vec<super::super::PreviewItem>,
        screen: Option<Screen>,
    }

    impl GestureFixture {
        fn new() -> Self {
            let mut graph = Graph::default();
            let id = graph.add(NodeKind::Point, [0.; 2]).unwrap();
            let tree = Tree::single(Value::Point([0.; 3]));
            let mut view = super::super::Viewport {
                first_fit: false,
                span: 220.,
                ..Default::default()
            };
            view.gumball.enabled = true;
            view.gumball.sync(Some((Key { id, revision: 1 }, &graph, &tree)));
            let mut fixture = Self {
                ctx: egui::Context::default(),
                view,
                graph,
                items: vec![super::super::PreviewItem { node_id: id, tree, selected: true }],
                screen: None,
            };
            fixture.frame(vec![]);
            fixture
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let _ = self.ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let rect = ui.available_rect_before_wrap();
                        self.view.show(ui, &self.items);
                        self.screen = self.view.gumball.screen(self.view.camera(rect));
                    });
                },
            );
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            self.frame(vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }

        fn press_handle(&mut self) -> (Screen, Pos2) {
            let screen = self.screen.unwrap();
            let start = screen.origin + screen.handle(Constraint::X);
            self.frame(vec![egui::Event::PointerMoved(start)]);
            self.button(start, true);
            assert!(self.view.gumball.capture, "handle press must capture input");
            (screen, start)
        }
    }

    #[test]
    fn handle_drag_previews_without_editing_then_commits_release_position() {
        let mut f = GestureFixture::new();
        let before = f.graph.clone();
        let yaw = f.view.yaw;
        let (screen, start) = f.press_handle();
        f.frame(vec![egui::Event::PointerMoved(start + screen.axes[0] * 0.4)]);
        assert_eq!(f.graph, before);
        assert!(f.view.gumball.take_commit().is_none());
        assert!(f.view.gumball.amount[0] > 0.);
        let end = start + screen.axes[0] * 0.75;
        f.button(end, false);
        assert_eq!(f.view.yaw, yaw);
        let commit = f.view.gumball.take_commit().expect("release should commit");
        let expected = screen.delta(end - start, Constraint::X, Mode::Move).unwrap();
        let [Step::Move(actual)] = commit.steps.as_slice() else {
            panic!("expected one Move");
        };
        near(*actual, expected);
        assert!(commit.apply(&mut f.graph).unwrap().is_some());
        assert_eq!(f.graph.nodes.len(), before.nodes.len() + 1);
        assert!(f.view.gumball.take_commit().is_none());
    }

    #[test]
    fn focus_loss_or_stale_revision_cancels_captured_drag() {
        for stale in [false, true] {
            let mut f = GestureFixture::new();
            let (screen, start) = f.press_handle();
            let end = start + screen.axes[0] * 0.5;
            f.frame(vec![egui::Event::PointerMoved(end)]);
            if stale {
                f.view.gumball.sync(None);
                f.view.box_select_enabled = false;
            } else {
                f.frame(vec![egui::Event::WindowFocused(false), egui::Event::WindowFocused(true)]);
            }
            f.button(end, false);
            assert!(f.view.gumball.take_commit().is_none());
            assert!(!f.view.gumball.capture);
            assert_eq!(f.graph.nodes.len(), 1);
        }
    }

    #[test]
    fn handle_click_does_not_commit_or_pick() {
        let mut f = GestureFixture::new();
        let (_, start) = f.press_handle();
        f.button(start, false);
        assert!(f.view.gumball.take_commit().is_none());
        assert!(!f.view.gumball.capture);
    }

    #[test]
    fn screen_constraints_reject_edge_on_and_scale_independently() {
        let screen = Screen { origin: Pos2::ZERO,
            axes: [Vec2::new(60., 0.), Vec2::new(0., 60.), Vec2::new(0., 0.)], length: 12. };
        near(screen.delta(Vec2::new(30., 15.), Constraint::Xy, Mode::Move).unwrap(), [6., 3., 0.]);
        near(screen.delta(Vec2::new(60., 30.), Constraint::Xy, Mode::Scale).unwrap(), [2., 1.5, 1.]);
        assert!(screen.delta(Vec2::new(30., 15.), Constraint::Zx, Mode::Move).is_none());
    }

    // Scale-only fixtures. Expected coordinates are independent of Operation::plan.
    fn scale_camera() -> Camera {
        Camera {
            right: [0.6, -0.8, 0.],
            up: [0.48, 0.36, -0.8],
            eye: [0.64, 0.48, 0.6],
            target: [0.; 3],
            scale: 0.25,
            center: Pos2::new(400., 300.),
            perspective: false,
            distance: 1000.,
        }
    }

    fn scale_painted_shapes(g: &Gumball, camera: Camera) -> Vec<egui::Shape> {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 600.));
        ctx.run(
            egui::RawInput {
                screen_rect: Some(rect),
                ..Default::default()
            },
            |ctx| {
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("scale_fixture"),
                ));
                g.paint(&painter, camera, rect);
            },
        )
        .shapes
        .into_iter()
        .map(|s| s.shape)
        .collect()
    }

    fn scale_has_point(shapes: &[egui::Shape], expected: Pos2) -> bool {
        shapes.iter().any(|shape| {
            matches!(shape, egui::Shape::Circle(c)
                if c.center.distance(expected) < 0.01
                    && c.radius == 4.
                    && c.stroke.color == Color32::from_rgb(235, 175, 75))
        })
    }

    fn scale_evaluated_point(graph: &Graph, id: NodeId) -> V3 {
        let evaluated = nodes::engine::Evaluator::default().evaluate(graph, &|| false);
        let tree = evaluated.outputs[&id].as_ref().unwrap();
        let Value::Point(p) = &tree.branches.values().next().unwrap()[0] else {
            panic!("expected evaluated point");
        };
        *p
    }

    fn scale_point_graph() -> (Graph, NodeId, NodeId, NodeId) {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::Point, [0.; 2]).unwrap();
        let node = graph.node_mut(id).unwrap();
        for (key, value) in [("x", 13.), ("y", 24.), ("z", 35.)] {
            node.params.insert(key.into(), value);
        }
        let out = graph.add(NodeKind::Output, [250., 0.]).unwrap();
        let other = graph.add(NodeKind::Output, [250., 200.]).unwrap();
        graph.connect(id, out, "geometry").unwrap();
        graph.connect(id, other, "geometry").unwrap();
        (graph, id, out, other)
    }

    #[test]
    fn scale_fixture_numeric_axes_planes_uniform_and_local_pivot() {
        let pivot = [10., 20., 30.];
        let original = [13., 24., 35.];
        let cases = [
            (Constraint::X, [2., 9., 9.], [0.; 3], [16., 24., 35.]),
            (Constraint::Y, [9., 0.5, 9.], [0.; 3], [13., 22., 35.]),
            (Constraint::Z, [9., 9., 3.], [0.; 3], [13., 24., 45.]),
            (Constraint::Xy, [2., 0.5, 9.], [0.; 3], [16., 22., 35.]),
            (Constraint::Yz, [9., 0.5, 3.], [0.; 3], [13., 22., 45.]),
            (Constraint::Zx, [2., 9., 3.], [0.; 3], [16., 24., 45.]),
            (Constraint::All, [2., 99., 0.01], [0.; 3], [16., 28., 40.]),
            (Constraint::X, [2., 1., 1.], [0., 0., 90.], [13., 28., 35.]),
            (Constraint::X, [0.01, 1., 1.], [0.; 3], [10.03, 24., 35.]),
            (Constraint::All, [100.; 3], [0., 0., 90.], [310., 420., 530.]),
        ];
        for (constraint, amount, angles, expected) in cases {
            let (mut graph, source, out, other) = scale_point_graph();
            let before = graph.clone();
            let tree = Tree::single(Value::Point(scale_evaluated_point(&graph, out)));
            let mut g = Gumball {
                enabled: true,
                mode: Mode::Scale,
                constraint,
                local: true,
                angles,
                ..Default::default()
            };
            g.sync(Some((Key { id: out, revision: 1 }, &graph, &tree)));
            g.custom_pivot = true;
            g.pivot = pivot;
            g.amount = amount;
            let operation = g.operation().unwrap();
            near(point(operation, original), expected);
            near(point(operation, pivot), pivot);
            let camera = scale_camera();
            let shapes = scale_painted_shapes(&g, camera);
            assert!(scale_has_point(&shapes, camera.project(expected)));
            assert_eq!(graph, before);
            assert!(g.take_commit().is_none());

            g.apply_draft();
            assert!(g.error.is_none());
            assert_eq!(g.amount, [1.; 3]);
            let commit = g.take_commit().expect("numeric scale must emit a commit");
            assert_eq!(commit.apply(&mut graph).unwrap(), Some(out));
            near(scale_evaluated_point(&graph, out), expected);
            near(scale_evaluated_point(&graph, other), original);
            assert_eq!(graph.node(source), before.node(source));
            assert_eq!(graph.node(other), before.node(other));
            assert!(g.take_commit().is_none());
        }
    }

    #[test]
    fn scale_fixture_curve_and_mesh_preview_matches_evaluated_vertices() {
        for kind in [NodeKind::Circle, NodeKind::Box] {
            let mut graph = Graph::default();
            let id = graph.add(kind, [0.; 2]).unwrap();
            let before = graph.clone();
            let evaluation = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
            let tree = evaluation.outputs[&id].as_ref().unwrap();
            let mut g = Gumball {
                enabled: true,
                mode: Mode::Scale,
                constraint: Constraint::Xy,
                ..Default::default()
            };
            g.sync(Some((Key { id, revision: 1 }, &graph, tree)));
            let target = g.target.as_ref().expect("supported preview geometry");
            let pivot = target.center();
            assert_eq!(g.operation().unwrap().pivot, pivot);
            let wires = target.wires.clone();
            assert!(!wires.is_empty());
            g.amount = [2., 0.5, 1.];
            let expected = |p: V3| {
                [
                    pivot[0] + (p[0] - pivot[0]) * 2.,
                    pivot[1] + (p[1] - pivot[1]) * 0.5,
                    p[2],
                ]
            };
            let camera = scale_camera();
            let shapes = scale_painted_shapes(&g, camera);
            for [a, b] in wires {
                let a = camera.project(expected(a));
                let b = camera.project(expected(b));
                if a != b {
                    assert!(shapes.iter().any(|shape| {
                        matches!(shape, egui::Shape::LineSegment { points, stroke }
                            if stroke.width == 1.
                                && stroke.color == Color32::from_rgb(235, 175, 75)
                                && points[0].distance(a) < 0.01
                                && points[1].distance(b) < 0.01)
                    }));
                }
            }
            assert_eq!(graph, before);
            g.apply_draft();
            let new_id = g
                .take_commit()
                .unwrap()
                .apply(&mut graph)
                .unwrap()
                .unwrap();
            assert_ne!(id, new_id);
            assert_eq!(graph.node(id), before.node(id));
            let after = nodes::engine::Evaluator::default().evaluate(&graph, &|| false);
            let new_tree = after.outputs[&new_id].as_ref().unwrap();
            assert_eq!(tree.branches.keys().collect::<Vec<_>>(), new_tree.branches.keys().collect::<Vec<_>>());
            for (path, values) in &tree.branches {
                let new_values = &new_tree.branches[path];
                assert_eq!(values.len(), new_values.len());
                for (old, new) in values.iter().zip(new_values) {
                    let (old_points, new_points) = match (old, new) {
                        (Value::Curve(a), Value::Curve(b)) => {
                            assert_eq!(a.closed, b.closed);
                            (&a.points, &b.points)
                        }
                        (Value::Mesh(a), Value::Mesh(b)) => {
                            assert_eq!(a.triangles, b.triangles);
                            (&a.vertices, &b.vertices)
                        }
                        _ => panic!("unexpected shape type"),
                    };
                    assert_eq!(old_points.len(), new_points.len());
                    for (&a, &b) in old_points.iter().zip(new_points) {
                        near(b, expected(a));
                    }
                }
            }
        }
    }

    #[test]
    fn scale_fixture_screen_axes_planes_and_supported_limits() {
        let screen = Screen {
            origin: Pos2::ZERO,
            axes: [
                Vec2::new(60., 0.),
                Vec2::new(0., 60.),
                Vec2::new(36., 48.),
            ],
            length: 12.,
        };
        for (constraint, axis) in [(Constraint::X, 0), (Constraint::Y, 1), (Constraint::Z, 2)] {
            let mut expected = [1.; 3];
            expected[axis] = 1.5;
            near(
                screen.delta(screen.axes[axis] * 0.5, constraint, Mode::Scale).unwrap(),
                expected,
            );
            expected[axis] = 0.01;
            near(
                screen.delta(screen.axes[axis] * -2., constraint, Mode::Scale).unwrap(),
                expected,
            );
            expected[axis] = 100.;
            near(
                screen.delta(screen.axes[axis] * 200., constraint, Mode::Scale).unwrap(),
                expected,
            );
        }
        for (constraint, i, j) in [
            (Constraint::Xy, 0, 1),
            (Constraint::Yz, 1, 2),
            (Constraint::Zx, 2, 0),
        ] {
            let mut expected = [1.; 3];
            expected[i] = 2.;
            expected[j] = 0.5;
            near(
                screen.delta(screen.axes[i] - screen.axes[j] * 0.5, constraint, Mode::Scale).unwrap(),
                expected,
            );
        }
        let h = screen.handle(Constraint::All);
        for (drag, factor) in [(0.5, 1.5), (-2., 0.01), (200., 100.)] {
            near(screen.delta(h * drag, Constraint::All, Mode::Scale).unwrap(), [factor; 3]);
        }
    }

    #[test]
    fn scale_fixture_invalid_identity_and_numeric_cancel_do_not_edit() {
        let (graph, _, out, _) = scale_point_graph();
        let before = graph.clone();
        let tree = Tree::single(Value::Point([13., 24., 35.]));
        let mut g = Gumball {
            enabled: true,
            mode: Mode::Scale,
            constraint: Constraint::All,
            ..Default::default()
        };
        g.sync(Some((Key { id: out, revision: 1 }, &graph, &tree)));
        g.custom_pivot = true;
        g.pivot = [10., 20., 30.];
        for invalid in [0., -1., 0.009, 100.01, f64::NAN, f64::INFINITY] {
            g.amount = [invalid, 1., 1.];
            g.apply_draft();
            assert!(g.error.is_some());
            assert!(g.take_commit().is_none());
        }
        g.amount = [2.; 3];
        let camera = scale_camera();
        let scaled = camera.project([16., 28., 40.]);
        assert!(scale_has_point(&scale_painted_shapes(&g, camera), scaled));
        g.cancel();
        assert_eq!(g.amount, [1.; 3]);
        assert!(g.take_commit().is_none());
        assert!(!scale_has_point(&scale_painted_shapes(&g, camera), scaled));
        let mut unchanged = graph.clone();
        g.apply_draft();
        assert_eq!(g.take_commit().unwrap().apply(&mut unchanged).unwrap(), None);
        assert_eq!(unchanged, before);
        assert_eq!(graph, before);
    }

    fn scale_gesture_fixture(constraint: Constraint) -> GestureFixture {
        let mut f = GestureFixture::new();
        let id = f.items[0].node_id;
        let p = [3., 4., 5.];
        let node = f.graph.node_mut(id).unwrap();
        for (key, value) in ["x", "y", "z"].into_iter().zip(p) {
            node.params.insert(key.into(), value);
        }
        f.items[0].tree = Tree::single(Value::Point(p));
        f.view.gumball.mode = Mode::Scale;
        f.view.gumball.constraint = constraint;
        f.view.gumball.sync(Some((
            Key { id, revision: 2 },
            &f.graph,
            &f.items[0].tree,
        )));
        f.view.gumball.custom_pivot = true;
        f.view.gumball.pivot = [0.; 3];
        f.frame(vec![]);
        f
    }

    #[test]
    fn scale_fixture_pointer_release_uses_final_factor_once() {
        for constraint in [Constraint::X, Constraint::All] {
            let mut f = scale_gesture_fixture(constraint);
            let before = f.graph.clone();
            let screen = f.screen.unwrap();
            let handle = screen.handle(constraint);
            let start = screen.origin + handle;
            f.frame(vec![egui::Event::PointerMoved(start)]);
            f.button(start, true);
            assert!(f.view.gumball.capture);
            f.frame(vec![egui::Event::PointerMoved(start + handle * 0.5)]);
            assert_eq!(f.graph, before);
            assert!(f.view.gumball.take_commit().is_none());
            assert!((f.view.gumball.amount[0] - 1.5).abs() < 1e-5);
            f.button(start + handle * 0.75, false);
            assert!(!f.view.gumball.capture);
            assert_eq!(f.view.gumball.amount, [1.; 3]);
            let id = f.view.gumball.take_commit().unwrap().apply(&mut f.graph).unwrap().unwrap();
            let expected = if constraint == Constraint::X {
                [5.25, 4., 5.]
            } else {
                [5.25, 7., 8.75]
            };
            for (actual, expected) in scale_evaluated_point(&f.graph, id).into_iter().zip(expected) {
                assert!((actual - expected).abs() < 1e-5);
            }
            assert!(f.view.gumball.take_commit().is_none());
            assert_eq!(f.graph.nodes.len(), before.nodes.len() + 1);
        }
    }

    #[test]
    fn scale_fixture_pointer_cancel_escape_focus_or_stale() {
        for reason in 0..3 {
            let mut f = scale_gesture_fixture(Constraint::All);
            let before = f.graph.clone();
            let screen = f.screen.unwrap();
            let handle = screen.handle(Constraint::All);
            let start = screen.origin + handle;
            f.frame(vec![egui::Event::PointerMoved(start)]);
            f.button(start, true);
            assert!(f.view.gumball.capture);
            let end = start + handle * 0.5;
            f.frame(vec![egui::Event::PointerMoved(end)]);
            assert!(f.view.gumball.amount[0] > 1.);
            match reason {
                0 => f.frame(vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }]),
                1 => f.frame(vec![
                    egui::Event::WindowFocused(false),
                    egui::Event::WindowFocused(true),
                ]),
                _ => {
                    f.view.gumball.sync(None);
                    f.view.box_select_enabled = false;
                }
            }
            f.button(end, false);
            assert_eq!(f.view.gumball.amount, [1.; 3]);
            assert!(!f.view.gumball.capture);
            assert!(f.view.gumball.take_commit().is_none());
            assert_eq!(f.graph, before);
        }
    }
}
