//! UI-only socket focus and state flags for the normal canvas.
//! Endpoint operations intentionally delegate to the existing Graph contract.
//! Native named outputs/fan-in must replace this legacy lookup after #1042.
use super::{GraphCanvas, WIDTH, display_input, display_output};
use crate::{melt, theme};
use eframe::egui::{self, Align2, FontId, Id, Key, Modifiers, Painter, Pos2, Rect, Sense, Stroke};
use nodes::{
    model::{Graph, Node, NodeId},
    multi_port::{OutputPort, PRIMARY_PORT, PortRef},
    persistence::Project,
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Socket {
    Output(PortRef),
    Input(NodeId, &'static str),
}

impl Socket {
    fn node(self) -> NodeId {
        match self {
            Self::Output(source) => source.node,
            Self::Input(id, _) => id,
        }
    }

    fn anchor(self, project: &Project, rect: Rect, folded: &BTreeSet<NodeId>) -> Option<Pos2> {
        self.anchor_for(&project.graph, project, rect, folded)
    }

    fn anchor_for(
        self,
        graph: &impl PortAccess,
        project: &Project,
        rect: Rect,
        folded: &BTreeSet<NodeId>,
    ) -> Option<Pos2> {
        let node = graph.graph().node(self.node())?;
        let compact = folded.contains(&node.id);
        match self {
            Self::Output(source) => {
                let (ordinal, _) = output_port(graph, source)?;
                let primary = display_output(node, rect, project.pan, project.zoom, compact);
                // Additional output rows extend below the existing primary footer.
                // The native card must reserve the same rows when it adopts this API.
                Some(primary + egui::vec2(0., 27. * ordinal as f32 * project.zoom))
            }
            Self::Input(_, key) => {
                let index = node.kind.spec().inputs.iter().position(|s| s.key == key)?;
                Some(display_input(
                    node,
                    index,
                    rect,
                    project.pan,
                    project.zoom,
                    compact,
                ))
            }
        }
    }

    fn label(self, graph: &impl PortAccess) -> Option<String> {
        let node = graph.graph().node(self.node())?;
        match self {
            Self::Output(source) => {
                let (_, port) = output_port(graph, source)?;
                Some(format!("{}：{} の出力", node.name, output_caption(port)))
            }
            Self::Input(_, key) => {
                let spec = node.kind.spec().inputs.iter().find(|s| s.key == key)?;
                Some(format!(
                    "{}：{}の入力、{}",
                    node.name,
                    spec.kind.label(),
                    spec.label
                ))
            }
        }
    }
}

/// The ordinary Graph can route only the legacy primary output. Do not expose
/// the additional tagged projections as usable ordinary sockets.
pub(super) fn primary_output(node: &Node) -> OutputPort {
    OutputPort {
        id: PRIMARY_PORT,
        label: "Result",
        kind: node.kind.spec().output,
    }
}

pub(super) fn output_caption(port: OutputPort) -> String {
    format!("{} · {}", port.label, port.kind.label())
}

pub(super) fn output_connection_label(fanout: usize) -> String {
    if fanout == 0 {
        "未接続（0 本）".into()
    } else {
        format!("接続先: {fanout} 本")
    }
}

/// Shared by the ordinary pointer socket and the named-output layout fixture.
pub(super) fn output_hit_rect(anchor: Pos2, zoom: f32) -> Rect {
    Rect::from_center_size(anchor, egui::vec2(24., 24.) * zoom)
}

/// UI boundary only. Normal canvas delegates to Graph; the tagged
/// endpoint adapter is exercised in tests until native graph adoption.
/// Whole-input compare-and-replace mirrors the #1042 public contract.
trait PortAccess {
    fn graph(&self) -> &Graph;
    fn output_ports(&self, node: &Node) -> Vec<OutputPort>;
    fn connect_endpoint(&mut self, source: PortRef, to: NodeId, key: &str) -> Result<(), String>;
    fn incoming(&self, to: NodeId, key: &str) -> Vec<PortRef>;
    fn replace_inputs(
        &mut self,
        to: NodeId,
        key: &str,
        expected: &[PortRef],
        next: &[PortRef],
    ) -> Result<(), String>;
}

impl PortAccess for Graph {
    fn graph(&self) -> &Graph {
        self
    }

    fn output_ports(&self, node: &Node) -> Vec<OutputPort> {
        vec![primary_output(node)]
    }

    fn connect_endpoint(&mut self, source: PortRef, to: NodeId, key: &str) -> Result<(), String> {
        if source.port != PRIMARY_PORT {
            return Err("通常キャンバスはこの出力にまだ対応していません。".into());
        }
        self.connect(source.node, to, key)
    }

    fn incoming(&self, to: NodeId, key: &str) -> Vec<PortRef> {
        self.node(to)
            .and_then(|node| node.inputs.get(key).copied())
            .map(PortRef::primary)
            .into_iter()
            .collect()
    }

    fn replace_inputs(
        &mut self,
        to: NodeId,
        key: &str,
        expected: &[PortRef],
        next: &[PortRef],
    ) -> Result<(), String> {
        if self.incoming(to, key).as_slice() != expected {
            return Err("入力の接続が変更されました。".into());
        }
        match next {
            [] => {
                self.disconnect(to, key);
                Ok(())
            }
            [source] => self.connect_endpoint(*source, to, key),
            _ => Err("複数入力はまだ通常キャンバスに統合されていません。".into()),
        }
    }
}

/// Resolve stable identity against the current declaration, never its old row.
fn output_port(graph: &impl PortAccess, source: PortRef) -> Option<(usize, OutputPort)> {
    let node = graph.graph().node(source.node)?;
    graph
        .output_ports(node)
        .into_iter()
        .enumerate()
        .find(|(_, port)| port.id == source.port)
}

/// Graph order, then declared output order, then declared input order.
fn sockets(graph: &impl PortAccess) -> Vec<Socket> {
    let mut result = Vec::new();
    for node in &graph.graph().nodes {
        result.extend(graph.output_ports(node).into_iter().map(|port| {
            Socket::Output(PortRef {
                node: node.id,
                port: port.id,
            })
        }));
        result.extend(
            node.kind
                .spec()
                .inputs
                .iter()
                .map(|spec| Socket::Input(node.id, spec.key)),
        );
    }
    result
}

/// A UI reorder is a permutation, not a new graph. Backend compares the
/// observed sequence atomically before publishing.
fn move_source(
    graph: &mut impl PortAccess,
    to: NodeId,
    key: &str,
    expected: &[PortRef],
    source: PortRef,
    to_index: usize,
) -> Result<(), String> {
    let from = expected
        .iter()
        .position(|port| *port == source)
        .ok_or("移動する接続が見つかりません。")?;
    if to_index >= expected.len() {
        return Err("入力の接続順序が範囲外です。".into());
    }
    if from == to_index {
        // A delayed no-op must not report success for a stale observation.
        return if graph.incoming(to, key).as_slice() == expected {
            Ok(())
        } else {
            Err("入力の接続が変更されました。".into())
        };
    }
    let mut next = expected.to_vec();
    next.remove(from);
    next.insert(to_index, source);
    graph.replace_inputs(to, key, expected, &next)
}

/// Present the identity and position of the selected incoming connection.
fn incoming_label(
    graph: &impl PortAccess,
    to: NodeId,
    key: &str,
    selected: Option<PortRef>,
) -> Option<String> {
    let sources = graph.incoming(to, key);
    let source = selected.or_else(|| sources.first().copied())?;
    let Some(index) = sources.iter().position(|port| *port == source) else {
        return Some("選択した接続は変更されました。".into());
    };
    let name = graph
        .graph()
        .node(source.node)
        .map_or("不明な出力元", |node| node.name.as_str());
    let (_, port) = output_port(graph, source)?;
    Some(format!(
        "接続 {}/{}：{name} · {}",
        index + 1,
        sources.len(),
        output_caption(port)
    ))
}

#[derive(Default)]
pub(super) struct KeyboardPorts {
    focus: Option<Socket>,
    source: Option<PortRef>,
    selected_wire: Option<PortRef>,
}

fn focus_id() -> Id {
    Id::new("normal_canvas_keyboard_socket")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Toggle,
    Next,
    Previous,
    Enter,
    Disconnect,
    PreviousWire,
    NextWire,
    MoveWireUp,
    MoveWireDown,
    Cancel,
    Ignore,
}

fn command(key: Key, modifiers: Modifiers, active: bool) -> Option<Command> {
    if key == Key::F6 && modifiers == Modifiers::NONE {
        return Some(Command::Toggle);
    }
    if !active {
        return None;
    }
    if key == Key::Tab && modifiers == Modifiers::SHIFT {
        return Some(Command::Previous);
    }
    if modifiers == Modifiers::ALT {
        return match key {
            Key::ArrowLeft => Some(Command::PreviousWire),
            Key::ArrowRight => Some(Command::NextWire),
            Key::ArrowUp => Some(Command::MoveWireUp),
            Key::ArrowDown => Some(Command::MoveWireDown),
            _ => None,
        };
    }
    if modifiers != Modifiers::NONE {
        return None;
    }
    match key {
        Key::Tab => Some(Command::Next),
        Key::Enter => Some(Command::Enter),
        Key::Delete | Key::Backspace => Some(Command::Disconnect),
        Key::Escape => Some(Command::Cancel),
        _ => None,
    }
}

impl KeyboardPorts {
    pub(super) fn active(&self) -> bool {
        self.focus.is_some()
    }

    fn clear(&mut self, ctx: &egui::Context) {
        *self = Self::default();
        ctx.memory_mut(|m| m.surrender_focus(focus_id()));
    }

    fn step(&mut self, graph: &impl PortAccess, reverse: bool) {
        self.selected_wire = None;
        let ports = sockets(graph);
        if ports.is_empty() {
            self.focus = None;
            self.source = None;
            return;
        }
        let current = self
            .focus
            .and_then(|focus| ports.iter().position(|p| *p == focus));
        let next = match (current, reverse) {
            (Some(index), false) => (index + 1) % ports.len(),
            (Some(index), true) => (index + ports.len() - 1) % ports.len(),
            (None, false) => 0,
            (None, true) => ports.len() - 1,
        };
        self.focus = Some(ports[next]);
    }

    fn execute(
        &mut self,
        ctx: &egui::Context,
        graph: &mut impl PortAccess,
        action: Command,
    ) -> Result<(), String> {
        if self
            .source
            .is_some_and(|source| output_port(graph, source).is_none())
        {
            self.source = None;
        }
        match action {
            Command::Toggle => {
                if self.active() {
                    self.clear(ctx);
                } else {
                    self.step(graph, false);
                }
            }
            Command::Next => self.step(graph, false),
            Command::Previous => self.step(graph, true),
            Command::Cancel => {
                if self.source.take().is_none() {
                    self.clear(ctx);
                }
            }
            Command::Enter => match self.focus {
                Some(Socket::Output(source)) if output_port(graph, source).is_some() => {
                    self.source = Some(source);
                }
                Some(Socket::Input(to, key)) => {
                    let from = self
                        .source
                        .ok_or("先に出力端子を選んで Enter を押してください。")?;
                    // Graph::connect validates the type, baked target and cycle,
                    // and rolls back rejected changes; do not duplicate it.
                    graph.connect_endpoint(from, to, key)?;
                    self.source = None;
                    self.selected_wire = None;
                }
                _ => return Err("端子が見つかりません。".into()),
            },
            Command::Disconnect => match self.focus {
                Some(Socket::Input(to, key)) => {
                    let expected = graph.incoming(to, key);
                    if let Some(source) = self.selected_wire.or_else(|| expected.first().copied()) {
                        let index = expected
                            .iter()
                            .position(|port| *port == source)
                            .ok_or("選択した接続は変更されました。")?;
                        let mut next = expected.clone();
                        next.remove(index);
                        graph.replace_inputs(to, key, &expected, &next)?;
                    }
                    self.source = None;
                    self.selected_wire = None;
                }
                _ => return Err("切断する入力端子を選んでください。".into()),
            },
            Command::PreviousWire
            | Command::NextWire
            | Command::MoveWireUp
            | Command::MoveWireDown => {
                if let Some(Socket::Input(to, key)) = self.focus {
                    let expected = graph.incoming(to, key);
                    if let Some(source) = self.selected_wire.or_else(|| expected.first().copied()) {
                        let index = expected
                            .iter()
                            .position(|port| *port == source)
                            .ok_or("選択した接続は変更されました。")?;
                        let target = match action {
                            Command::PreviousWire | Command::MoveWireUp => index.saturating_sub(1),
                            _ => (index + 1).min(expected.len() - 1),
                        };
                        if matches!(action, Command::MoveWireUp | Command::MoveWireDown) {
                            move_source(graph, to, key, &expected, source, target)?;
                            self.selected_wire = Some(source);
                        } else {
                            self.selected_wire = Some(expected[target]);
                        }
                    }
                }
            }
            Command::Ignore => {}
        }
        Ok(())
    }

    /// Keep the focused socket within the canvas, including resized windows.
    /// All distances are logical egui points; no manual DPI scaling.
    pub(super) fn reveal(&self, project: &mut Project, rect: Rect, folded: &BTreeSet<NodeId>) {
        let Some(pos) = self
            .focus
            .and_then(|focus| focus.anchor(project, rect, folded))
        else {
            return;
        };
        if rect.width() <= 1. || rect.height() <= 1. {
            return;
        }
        let safe = if rect.width() > 100. && rect.height() > 110. {
            Rect::from_min_max(
                rect.min + egui::vec2(40., 35.),
                rect.max - egui::vec2(40., 55.),
            )
        } else {
            Rect::from_min_max(rect.center(), rect.center())
        };
        let target = egui::pos2(
            pos.x.clamp(safe.left(), safe.right()),
            pos.y.clamp(safe.top(), safe.bottom()),
        );
        let delta = target - pos;
        project.pan[0] = (project.pan[0] + delta.x).clamp(-1.0e7, 1.0e7);
        project.pan[1] = (project.pan[1] + delta.y).clamp(-1.0e7, 1.0e7);
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut egui::Ui,
        painter: &Painter,
        project: &Project,
        rect: Rect,
        folded: &BTreeSet<NodeId>,
    ) {
        let Some(socket) = self.focus else {
            return;
        };
        let Some((position, mut label)) = socket
            .anchor(project, rect, folded)
            .zip(socket.label(&project.graph))
        else {
            self.clear(ui.ctx());
            return;
        };
        if let Socket::Input(to, key) = socket
            && let Some(incoming) = incoming_label(&project.graph, to, key, self.selected_wire)
        {
            label.push_str(" · ");
            label.push_str(&incoming);
        }
        let painter = painter.with_clip_rect(rect);
        let target = Rect::from_center_size(position, egui::vec2(24., 24.));
        painter.rect_stroke(
            target,
            3,
            Stroke::new(2_f32, theme::ink()),
            egui::StrokeKind::Outside,
        );
        if let Some(source) = self
            .source
            .and_then(|source| Socket::Output(source).anchor(project, rect, folded))
        {
            painter.circle_stroke(source, 15., Stroke::new(2_f32, theme::teal()));
        }
        // Give the explicit mode one native focus target with a Japanese
        // accessible name; the ordinary mouse socket still owns its hitbox.
        let response = ui.interact(
            target.intersect(rect),
            focus_id(),
            Sense::focusable_noninteractive(),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, &label));
        if !response.has_focus() {
            response.request_focus();
        }

        let bar = Rect::from_min_max(
            rect.left_bottom() - egui::vec2(0., 29.),
            rect.right_bottom(),
        );
        painter.rect_filled(bar, 0, theme::canvas_bg());
        let prefix = if self.source.is_some() {
            "接続先"
        } else {
            "端子"
        };
        painter.text(
            bar.left_center() + egui::vec2(10., 0.),
            Align2::LEFT_CENTER,
            format!("{prefix}: {label} · Tab / Enter / Delete / Esc"),
            FontId::proportional(12.),
            theme::ink(),
        );
    }
}

impl GraphCanvas {
    pub(crate) fn cancel_keyboard_ports(&mut self, ctx: &egui::Context) {
        self.keyboard_ports.clear(ctx);
    }

    pub(crate) fn keyboard_ports_owns_focus(&self, ctx: &egui::Context) -> bool {
        self.keyboard_ports.active() && ctx.memory(|m| m.focused() == Some(focus_id()))
    }

    /// Called before global shortcuts. Only this explicit mode owns plain Tab,
    /// Enter and Delete; a normal Tab still opens the existing node palette.
    pub(crate) fn keyboard_port_key(
        &mut self,
        ctx: &egui::Context,
        project: &mut Project,
    ) -> Option<Result<(), String>> {
        let active = self.keyboard_ports.active();
        // A different focused widget owns its own keys. Check before consuming
        // any event, including Delete, Enter and Tab on the focus-change frame.
        if active && ctx.wants_keyboard_input() && !self.keyboard_ports_owns_focus(ctx) {
            self.cancel_keyboard_ports(ctx);
            return None;
        }
        let blocked = ctx.input(|i| {
            !i.raw.focused
                || i.pointer.any_down()
                || i.pointer.any_pressed()
                || i.events
                    .iter()
                    .any(|event| matches!(event, egui::Event::Ime(_)))
        }) || egui::Popup::is_any_open(ctx);
        if blocked {
            // A simultaneous pointer action or IME event must not turn the
            // mode's Delete into the application's Delete-selected command.
            let suppress = active
                && ctx.input(|i| {
                    i.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Key {
                                key,
                                pressed: true,
                                modifiers,
                                ..
                            } if command(*key, *modifiers, true).is_some()
                        )
                    })
                });
            self.cancel_keyboard_ports(ctx);
            return suppress.then_some(Ok(()));
        }
        if !active && ctx.wants_keyboard_input() {
            return None;
        }
        let action = ctx.input_mut(|i| {
            let mut action = None;
            i.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let Some(next) = command(*key, *modifiers, active) else {
                    return true;
                };
                if action.is_none() || action == Some(Command::Ignore) {
                    action = Some(if *repeat { Command::Ignore } else { next });
                }
                false
            });
            action
        });
        if let Some(action) = action {
            if action == Command::Toggle && !active {
                // Never share a mouse gesture with the keyboard mode.
                self.connecting = None;
                self.wire_drag = false;
            }
            let result = self.keyboard_ports.execute(ctx, &mut project.graph, action);
            if !self.keyboard_ports.active() {
                self.cancel_keyboard_ports(ctx);
            }
            Some(result)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NodeFlag {
    Preview,
    Disabled,
    Fixed,
}

impl NodeFlag {
    const ALL: [Self; 3] = [Self::Preview, Self::Disabled, Self::Fixed];

    fn active(self, node: &Node) -> bool {
        match self {
            Self::Preview => node.preview,
            Self::Disabled => node.off,
            Self::Fixed => node.baked.is_some(),
        }
    }

    fn tooltip(self, node: &Node) -> &'static str {
        match (self, self.active(node)) {
            (Self::Preview, true) => "プレビュー表示中：押すと非表示（計算は継続）",
            (Self::Preview, false) => "プレビュー非表示：押すと表示",
            (Self::Disabled, true) => "無効：押すと有効にする",
            (Self::Disabled, false) => "有効：押すと無効にする（出力なし）",
            (Self::Fixed, true) => "固定中：押すと固定を解除",
            (Self::Fixed, false) => "未固定：評価済みの値として固定",
        }
    }

    fn rect(self, card: Rect, zoom: f32) -> Rect {
        let x = match self {
            Self::Preview => WIDTH - 57.,
            Self::Disabled => WIDTH - 36.,
            Self::Fixed => WIDTH - 15.,
        };
        Rect::from_center_size(
            card.min + egui::vec2(x, 31.) * zoom,
            egui::vec2(19., 16.) * zoom,
        )
    }

    fn draw(self, painter: &Painter, rect: Rect, zoom: f32, active: bool) {
        let color = if active {
            match self {
                Self::Preview => theme::teal(),
                Self::Disabled => theme::error(),
                Self::Fixed => theme::ink(),
            }
        } else {
            theme::muted()
        };
        let c = rect.center();
        let at = |x, y| c + egui::vec2(x, y) * zoom;
        let stroke = Stroke::new((1.3 * zoom).max(0.8), color);
        match self {
            Self::Preview => {
                melt::eye(
                    painter,
                    Rect::from_center_size(c, egui::vec2(14., 14.) * zoom),
                    active,
                    color,
                );
            }
            Self::Disabled => {
                painter.circle_stroke(c, 5.5 * zoom, stroke);
                if active {
                    painter.line_segment([at(-4., 4.), at(4., -4.)], stroke);
                } else {
                    painter.line_segment([at(0., -3.), at(0., 3.)], stroke);
                }
            }
            Self::Fixed => {
                painter.rect_stroke(
                    Rect::from_center_size(at(0., 2.), egui::vec2(11., 7.) * zoom),
                    1,
                    stroke,
                    egui::StrokeKind::Inside,
                );
                painter.line_segment([at(-3., -1.5), at(-3., -5.)], stroke);
                painter.line_segment([at(-3., -5.), at(3., -5.)], stroke);
                if active {
                    painter.line_segment([at(3., -5.), at(3., -1.5)], stroke);
                    painter.circle_filled(at(0., 2.), 1.2 * zoom, color);
                }
            }
        }
    }
}

/// Return an intent; disable/fix operations are handled by existing app actions.
/// Preview uses the existing per-node toggle and EditTracker.
pub(super) fn node_flags(
    ui: &mut egui::Ui,
    painter: &Painter,
    card: Rect,
    zoom: f32,
    node: &Node,
    over_map: bool,
) -> Option<NodeFlag> {
    let mut action = None;
    for flag in NodeFlag::ALL {
        let rect = flag.rect(card, zoom);
        flag.draw(painter, rect, zoom, flag.active(node));
        if !over_map
            && ui
                .interact(
                    rect,
                    Id::new(("node_flag", node.id, flag as u8)),
                    Sense::click(),
                )
                .on_hover_text(flag.tooltip(node))
                .clicked()
        {
            action = Some(flag);
        }
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::{model::NodeKind, multi_port::PortProject};

    impl PortAccess for PortProject {
        fn graph(&self) -> &Graph {
            &self.project.graph
        }

        fn output_ports(&self, node: &Node) -> Vec<OutputPort> {
            nodes::multi_port::declared_outputs(node.kind)
        }

        fn connect_endpoint(
            &mut self,
            source: PortRef,
            to: NodeId,
            key: &str,
        ) -> Result<(), String> {
            self.connect(source, to, key)
        }

        fn incoming(&self, to: NodeId, key: &str) -> Vec<PortRef> {
            self.wires
                .iter()
                .filter(|wire| wire.to == to && wire.input == key)
                .map(|wire| wire.from)
                .collect()
        }

        fn replace_inputs(
            &mut self,
            to: NodeId,
            key: &str,
            expected: &[PortRef],
            next: &[PortRef],
        ) -> Result<(), String> {
            if expected.len() > 1 || next.len() > 1 {
                return Err("tagged adapter has only one source per input".into());
            }
            self.replace_input_wire(expected.first().copied(), next.first().copied(), to, key)
                .map(|_| ())
        }
    }

    /// Test-only ordered sequence fixture; no duplicate production graph model.
    /// Only one input is needed to test the UI permutation and stale CAS.
    struct OrderedFixture {
        graph: Graph,
        to: NodeId,
        sources: Vec<PortRef>,
        extra_outputs: Vec<(NodeId, OutputPort)>,
    }

    impl PortAccess for OrderedFixture {
        fn graph(&self) -> &Graph {
            &self.graph
        }

        fn output_ports(&self, node: &Node) -> Vec<OutputPort> {
            let mut ports = self.graph.output_ports(node);
            ports.extend(
                self.extra_outputs
                    .iter()
                    .filter_map(|(id, port)| (*id == node.id).then_some(*port)),
            );
            ports
        }

        fn connect_endpoint(
            &mut self,
            source: PortRef,
            to: NodeId,
            key: &str,
        ) -> Result<(), String> {
            if to != self.to || key != "a" || output_port(self, source).is_none() {
                return Err("unknown ordered fixture endpoint".into());
            }
            self.sources.push(source);
            Ok(())
        }

        fn incoming(&self, to: NodeId, key: &str) -> Vec<PortRef> {
            if to == self.to && key == "a" {
                self.sources.clone()
            } else {
                Vec::new()
            }
        }

        fn replace_inputs(
            &mut self,
            to: NodeId,
            key: &str,
            expected: &[PortRef],
            next: &[PortRef],
        ) -> Result<(), String> {
            if to != self.to || key != "a" || self.sources.as_slice() != expected {
                return Err("stale ordered fixture".into());
            }
            self.sources = next.to_vec();
            Ok(())
        }
    }

    fn focus_socket(ports: &mut KeyboardPorts, graph: &impl PortAccess, desired: Socket) {
        for _ in 0..sockets(graph).len() {
            if ports.focus == Some(desired) {
                return;
            }
            ports.step(graph, false);
        }
        assert_eq!(ports.focus, Some(desired));
    }

    #[test]
    fn keyboard_ordered_input_permutation_and_single_wire_cut() {
        let (mut graph, a, to) = fixture();
        let b = graph.add(NodeKind::Number, [30., 100.]).unwrap();
        let c = graph.add(NodeKind::Number, [30., 200.]).unwrap();
        let [a, b, c] = [a, b, c].map(PortRef::primary);
        let mut backend = OrderedFixture {
            graph,
            to,
            sources: vec![a, b, c],
            extra_outputs: Vec::new(),
        };
        let mut ports = KeyboardPorts {
            focus: Some(Socket::Input(to, "a")),
            ..Default::default()
        };
        let ctx = egui::Context::default();
        assert_eq!(
            command(Key::ArrowRight, Modifiers::ALT, true),
            Some(Command::NextWire)
        );
        ports
            .execute(&ctx, &mut backend, Command::NextWire)
            .unwrap();
        ports
            .execute(&ctx, &mut backend, Command::MoveWireUp)
            .unwrap();
        assert_eq!(backend.sources, [b, a, c]);
        assert_eq!(ports.selected_wire, Some(b));
        assert!(
            incoming_label(&backend, to, "a", Some(b))
                .unwrap()
                .starts_with("接続 1/3")
        );
        assert!(move_source(&mut backend, to, "a", &[a, b, c], a, 0).is_err());
        assert!(move_source(&mut backend, to, "a", &[a, b, c], a, 2).is_err());
        assert_eq!(backend.sources, [b, a, c]);
        ports
            .execute(&ctx, &mut backend, Command::MoveWireDown)
            .unwrap();
        assert_eq!(backend.sources, [a, b, c]);
        ports
            .execute(&ctx, &mut backend, Command::Disconnect)
            .unwrap();
        assert_eq!(backend.sources, [a, c]);

        ports.selected_wire = Some(b);
        assert_eq!(
            incoming_label(&backend, to, "a", Some(b)).as_deref(),
            Some("選択した接続は変更されました。")
        );
        assert!(
            ports
                .execute(&ctx, &mut backend, Command::Disconnect)
                .is_err()
        );
        assert_eq!(backend.sources, [a, c]);
    }

    #[test]
    fn dynamic_output_rows_use_identity_not_position_and_reject_removed_source() {
        use nodes::model::DataType;

        let (graph, from, to) = fixture();
        let first = PortRef {
            node: from,
            port: 7,
        };
        let second = PortRef {
            node: from,
            port: 42,
        };
        let mut backend = OrderedFixture {
            graph,
            to,
            sources: Vec::new(),
            extra_outputs: vec![
                (
                    from,
                    OutputPort {
                        id: first.port,
                        label: "Point",
                        kind: DataType::Point,
                    },
                ),
                (
                    from,
                    OutputPort {
                        id: second.port,
                        label: "Length",
                        kind: DataType::Number,
                    },
                ),
            ],
        };
        let node = backend.graph.node(from).unwrap();
        assert_eq!(
            primary_output(node),
            nodes::multi_port::declared_outputs(node.kind)[0]
        );
        assert_eq!(output_connection_label(0), "未接続（0 本）");
        assert_eq!(output_connection_label(2), "接続先: 2 本");
        let mut project = Project::new("dynamic fixture", backend.graph.clone());
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.));
        let rows = [PortRef::primary(from), first, second];
        for folded in [BTreeSet::new(), BTreeSet::from([from])] {
            for zoom in [0.38, 1., 1.25, 1.5, 2.] {
                project.zoom = zoom;
                let anchors = rows.map(|source| {
                    Socket::Output(source)
                        .anchor_for(&backend, &project, rect, &folded)
                        .unwrap()
                });
                for (i, anchor) in anchors.iter().enumerate() {
                    let hit = output_hit_rect(*anchor, zoom);
                    assert!(hit.contains(*anchor));
                    for other in &anchors[i + 1..] {
                        assert!(anchor.y < other.y);
                        assert!(!hit.intersects(output_hit_rect(*other, zoom)));
                    }
                }
            }
        }

        let label = Socket::Output(second).label(&backend).unwrap();
        assert!(label.contains("Length"));
        assert!(label.contains(DataType::Number.label()));
        let ctx = egui::Context::default();
        let mut ports = KeyboardPorts {
            focus: Some(Socket::Output(second)),
            ..Default::default()
        };
        ports.execute(&ctx, &mut backend, Command::Enter).unwrap();
        backend.extra_outputs.swap(0, 1);
        assert_eq!(output_port(&backend, second).unwrap().0, 1);
        assert_eq!(ports.source, Some(second));
        ports.focus = Some(Socket::Input(to, "a"));
        ports.execute(&ctx, &mut backend, Command::Enter).unwrap();
        assert_eq!(backend.sources, [second]);

        ports.focus = Some(Socket::Output(first));
        ports.execute(&ctx, &mut backend, Command::Enter).unwrap();
        backend
            .extra_outputs
            .retain(|(_, port)| port.id != first.port);
        assert!(Socket::Output(first).label(&backend).is_none());
        assert!(
            Socket::Output(first)
                .anchor_for(&backend, &project, rect, &BTreeSet::new())
                .is_none()
        );
        ports.focus = Some(Socket::Input(to, "a"));
        assert!(ports.execute(&ctx, &mut backend, Command::Enter).is_err());
        assert_eq!(backend.sources, [second]);
        assert!(ports.source.is_none());
        assert!(
            incoming_label(&backend, to, "a", Some(second))
                .unwrap()
                .contains("Length")
        );
    }

    fn fixture() -> (Graph, NodeId, NodeId) {
        let mut graph = Graph::default();
        let from = graph.add(NodeKind::Number, [30., 40.]).unwrap();
        let to = graph.add(NodeKind::Add, [450., 40.]).unwrap();
        (graph, from, to)
    }

    #[test]
    fn keyboard_mode_keeps_normal_tab_and_modified_shortcuts() {
        assert_eq!(command(Key::Tab, Modifiers::NONE, false), None);
        assert_eq!(command(Key::Delete, Modifiers::NONE, false), None);
        assert_eq!(
            command(Key::Tab, Modifiers::SHIFT, true),
            Some(Command::Previous)
        );
        assert_eq!(command(Key::Tab, Modifiers::CTRL, true), None);
        assert_eq!(
            command(Key::Enter, Modifiers::NONE, true),
            Some(Command::Enter)
        );
    }

    #[test]
    fn keyboard_socket_order_wraps_and_reuses_graph_connect_disconnect() {
        let (mut graph, from, to) = fixture();
        let ctx = egui::Context::default();
        let mut ports = KeyboardPorts::default();
        ports.execute(&ctx, &mut graph, Command::Toggle).unwrap();
        assert_eq!(ports.focus, Some(Socket::Output(PortRef::primary(from))));
        ports.execute(&ctx, &mut graph, Command::Enter).unwrap();
        for _ in 0..sockets(&graph).len() {
            if ports.focus == Some(Socket::Input(to, "a")) {
                break;
            }
            ports.execute(&ctx, &mut graph, Command::Next).unwrap();
        }
        assert_eq!(ports.focus, Some(Socket::Input(to, "a")));
        ports.execute(&ctx, &mut graph, Command::Enter).unwrap();
        assert_eq!(graph.node(to).unwrap().inputs.get("a"), Some(&from));
        ports
            .execute(&ctx, &mut graph, Command::Disconnect)
            .unwrap();
        assert!(!graph.node(to).unwrap().inputs.contains_key("a"));
        ports.focus = Some(Socket::Output(PortRef::primary(from)));
        ports.execute(&ctx, &mut graph, Command::Previous).unwrap();
        assert_eq!(ports.focus, sockets(&graph).last().copied());
    }

    #[test]
    fn keyboard_cycle_rejection_is_atomic_and_escape_preserves_graph() {
        let (mut graph, _, to) = fixture();
        let ctx = egui::Context::default();
        let mut ports = KeyboardPorts {
            focus: Some(Socket::Output(PortRef::primary(to))),
            ..Default::default()
        };
        let before = graph.clone();
        ports.execute(&ctx, &mut graph, Command::Enter).unwrap();
        ports.focus = Some(Socket::Input(to, "a"));
        assert!(ports.execute(&ctx, &mut graph, Command::Enter).is_err());
        assert_eq!(graph, before);
        assert_eq!(ports.source, Some(PortRef::primary(to)));
        ports.execute(&ctx, &mut graph, Command::Cancel).unwrap();
        assert!(ports.active());
        ports.execute(&ctx, &mut graph, Command::Cancel).unwrap();
        assert!(!ports.active());
        assert_eq!(graph, before);
    }

    #[test]
    fn distant_keyboard_socket_is_revealed_at_multiple_zooms() {
        let (mut graph, _, to) = fixture();
        graph.node_mut(to).unwrap().position = [4000., -3000.];
        let mut project = Project::new("keyboard", graph);
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(800., 500.));
        let ports = KeyboardPorts {
            focus: Some(Socket::Input(to, "a")),
            ..Default::default()
        };
        for zoom in [0.38, 1., 2.] {
            project.zoom = zoom;
            project.pan = [0., 0.];
            ports.reveal(&mut project, rect, &BTreeSet::new());
            let position = ports
                .focus
                .unwrap()
                .anchor(&project, rect, &BTreeSet::new())
                .unwrap();
            assert!(rect.shrink(30.).contains(position));
        }
    }

    #[test]
    fn flag_targets_are_distinct_and_inside_header_at_multiple_zooms() {
        for zoom in [0.38, 0.62, 1., 2.] {
            let card = Rect::from_min_size(Pos2::ZERO, egui::vec2(WIDTH, 43.) * zoom);
            let flags = NodeFlag::ALL.map(|flag| flag.rect(card, zoom));
            let disclosure = super::super::fold_button_rect(card, zoom);
            assert!(card.contains_rect(disclosure));
            for (index, rect) in flags.iter().enumerate() {
                assert!(card.contains_rect(*rect));
                assert!(!rect.intersects(disclosure));
                for other in &flags[index + 1..] {
                    assert!(!rect.intersects(*other));
                }
            }
        }
    }

    fn key_frame(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        key: Key,
        modifiers: Modifiers,
    ) {
        let mut handled = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.))),
                modifiers,
                events: vec![
                    egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: false,
                        modifiers,
                    },
                    egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: false,
                        repeat: false,
                        modifiers,
                    },
                ],
                ..Default::default()
            },
            |ctx| {
                handled = canvas.keyboard_port_key(ctx, project);
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = canvas.show_with_coordinate_keys(ui, project, None, false, true);
                });
            },
        );
        assert!(handled.is_some_and(|result| result.is_ok()));
    }

    #[test]
    fn compact_keyboard_wiring_at_scaled_dpi_keeps_graph_identity() {
        let (graph, from, to) = fixture();
        let mut project = Project::new("compact", graph);
        let mut canvas = GraphCanvas::default();
        let ctx = egui::Context::default();
        canvas.folded.insert(to);
        ctx.set_pixels_per_point(2.);
        let _ = pointer_frame(&ctx, &mut canvas, &mut project, vec![]);
        let before = project.graph.clone();
        let node = project.graph.node(to).unwrap();
        assert!(super::super::display_size(node, true).y < super::super::node_size(node).y);
        let steps = sockets(&project.graph)
            .iter()
            .position(|socket| *socket == Socket::Input(to, "a"))
            .unwrap();
        key_frame(&ctx, &mut canvas, &mut project, Key::F6, Modifiers::NONE);
        key_frame(&ctx, &mut canvas, &mut project, Key::Enter, Modifiers::NONE);
        for _ in 0..steps {
            key_frame(&ctx, &mut canvas, &mut project, Key::Tab, Modifiers::NONE);
        }
        key_frame(&ctx, &mut canvas, &mut project, Key::Enter, Modifiers::NONE);
        assert_eq!(project.graph.node(to).unwrap().inputs.get("a"), Some(&from));
        let rect = canvas.last_rect.unwrap();
        let anchor = Socket::Input(to, "a")
            .anchor(&project, rect, &canvas.folded)
            .unwrap();
        let target = super::super::nearest_wire_target(
            &project,
            rect,
            anchor,
            nodes::model::DataType::Number,
            &BTreeSet::new(),
            &canvas.folded,
        )
        .unwrap();
        assert_eq!((target.node, target.key), (to, "a"));
        key_frame(
            &ctx,
            &mut canvas,
            &mut project,
            Key::Delete,
            Modifiers::NONE,
        );
        assert_eq!(project.graph, before);
        assert!(canvas.folded.contains(&to));
        canvas.restore_graph(&project.graph);
        assert!(canvas.folded.is_empty());
    }

    #[test]
    fn tagged_adapter_routes_named_xyz_and_dispatch_endpoints_independently() {
        use nodes::{
            model::{Tree, Value},
            multi_port::{
                DISPATCH_A_PORT, DISPATCH_B_PORT, PortEvaluator, X_PORT, Y_PORT, Z_PORT,
                declared_outputs,
            },
        };
        use std::collections::BTreeMap;

        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [0., 0.]).unwrap();
        let dispatch = graph.add(NodeKind::SetDispatch, [0., 100.]).unwrap();
        let list = graph.add(NodeKind::Number, [-300., 100.]).unwrap();
        let pattern = graph.add(NodeKind::Number, [-300., 200.]).unwrap();
        let tree = |values: &[f64]| Tree {
            branches: BTreeMap::from([(
                vec![0],
                values.iter().copied().map(Value::Number).collect(),
            )]),
        };
        graph.bake_node(list, &tree(&[10., 20., 30., 40.])).unwrap();
        graph.bake_node(pattern, &tree(&[1., 0.])).unwrap();
        let node = graph.node_mut(point).unwrap();
        node.params.insert("x".into(), 3.);
        node.params.insert("y".into(), 7.);
        node.params.insert("z".into(), 11.);
        let targets: Vec<_> = (0..5)
            .map(|index| {
                graph
                    .add(NodeKind::Add, [300., index as f32 * 100.])
                    .unwrap()
            })
            .collect();
        for &target in &targets {
            graph
                .node_mut(target)
                .unwrap()
                .params
                .insert("b".into(), 0.);
        }
        let mut document = PortProject::from_legacy(Project::new("named", graph)).unwrap();
        let sources = [
            (point, X_PORT, "X"),
            (point, Y_PORT, "Y"),
            (point, Z_PORT, "Z"),
            (dispatch, DISPATCH_A_PORT, "A"),
            (dispatch, DISPATCH_B_PORT, "B"),
        ];
        let ctx = egui::Context::default();
        let mut keyboard = KeyboardPorts::default();
        keyboard
            .execute(&ctx, &mut document, Command::Toggle)
            .unwrap();
        for ((node, port, label), to) in sources.into_iter().zip(targets.iter().copied()) {
            let kind = document.project.graph.node(node).unwrap().kind;
            assert!(
                declared_outputs(kind)
                    .iter()
                    .any(|p| p.id == port && p.label == label)
            );
            let socket = Socket::Output(PortRef { node, port });
            let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.));
            let folded = BTreeSet::new();
            let anchor = socket
                .anchor_for(&document, &document.project, rect, &folded)
                .unwrap();
            let picked = sockets(&document)
                .into_iter()
                .filter(
                    |candidate| matches!(candidate, Socket::Output(source) if source.node == node),
                )
                .find(|candidate| {
                    candidate
                        .anchor_for(&document, &document.project, rect, &folded)
                        .is_some_and(|pos| {
                            output_hit_rect(pos, document.project.zoom).contains(anchor)
                        })
                })
                .unwrap();
            assert_eq!(picked, socket);
            assert!(socket.label(&document).unwrap().contains(label));
            focus_socket(&mut keyboard, &document, picked);
            keyboard
                .execute(&ctx, &mut document, Command::Enter)
                .unwrap();
            focus_socket(&mut keyboard, &document, Socket::Input(to, "a"));
            keyboard
                .execute(&ctx, &mut document, Command::Enter)
                .unwrap();
        }
        assert_eq!(document.wires.len(), 5);
        assert_eq!(document.wires[0].from.port, X_PORT);
        assert_eq!(document.wires[1].from.port, Y_PORT);
        assert_eq!(document.wires[2].from.port, Z_PORT);
        assert_eq!(document.wires[3].from.port, DISPATCH_A_PORT);
        assert_eq!(document.wires[4].from.port, DISPATCH_B_PORT);
        document
            .connect(PortRef::primary(list), dispatch, "list")
            .unwrap();
        document
            .connect(PortRef::primary(pattern), dispatch, "pattern")
            .unwrap();
        let before = document.clone();
        assert!(
            document
                .replace_input_wire(Some(PortRef::primary(point)), None, targets[0], "a")
                .is_err()
        );
        assert_eq!(document, before);
        let restored = PortProject::decode(&document.encode().unwrap()).unwrap();
        assert_eq!(restored, before);

        // Verify actual downstream values rather than just wire IDs. The
        // tagged evaluator is existing product code, not a new evaluator.
        let mut evaluator = PortEvaluator::default();
        let evaluation = evaluator.evaluate(&restored, &[], &|| false).unwrap();
        let expected: [&[f64]; 5] = [&[3.], &[7.], &[11.], &[10., 30.], &[20., 40.]];
        for (&target, expected) in targets.iter().zip(expected) {
            let output = evaluation.outputs[&PortRef::primary(target)]
                .as_ref()
                .unwrap();
            let actual: Vec<_> = output
                .branches
                .values()
                .flatten()
                .map(|value| value.number().unwrap())
                .collect();
            assert_eq!(actual.as_slice(), expected);
        }
        assert_eq!(restored, before);
        // Cut only A's selected downstream input; B and XYZ must remain intact.
        focus_socket(&mut keyboard, &document, Socket::Input(targets[3], "a"));
        keyboard
            .execute(&ctx, &mut document, Command::Disconnect)
            .unwrap();
        let mut expected = before.wires.clone();
        expected.retain(|wire| wire.to != targets[3] || wire.input != "a");
        assert_eq!(document.wires, expected);
    }

    #[test]
    fn keyboard_foreign_widget_keeps_delete_and_enter() {
        let (mut graph, from, to) = fixture();
        graph.connect(from, to, "a").unwrap();
        let mut project = Project::new("focus", graph);
        let ctx = egui::Context::default();
        let foreign = Id::new("foreign_text_field");
        for key in [Key::Delete, Key::Enter, Key::Tab] {
            let before = project.graph.clone();
            let mut canvas = GraphCanvas::default();
            canvas.keyboard_ports.focus = Some(Socket::Input(to, "a"));
            canvas.keyboard_ports.source = Some(PortRef::primary(from));
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    ctx.memory_mut(|memory| memory.request_focus(foreign));
                    assert!(canvas.keyboard_port_key(ctx, &mut project).is_none());
                    assert!(!canvas.keyboard_ports.active());
                    assert!(ctx.input(|input| input.key_pressed(key)));
                    assert_eq!(ctx.memory(|memory| memory.focused()), Some(foreign));
                },
            );
            assert_eq!(project.graph, before);
        }
    }

    #[test]
    fn normal_canvas_raw_keyboard_connect_and_cut() {
        let (graph, from, to) = fixture();
        let mut project = Project::new("keyboard", graph);
        let mut canvas = GraphCanvas::default();
        let ctx = egui::Context::default();
        let steps = sockets(&project.graph)
            .iter()
            .position(|socket| *socket == Socket::Input(to, "a"))
            .unwrap();
        key_frame(&ctx, &mut canvas, &mut project, Key::F6, Modifiers::NONE);
        key_frame(&ctx, &mut canvas, &mut project, Key::Enter, Modifiers::NONE);
        for _ in 0..steps {
            key_frame(&ctx, &mut canvas, &mut project, Key::Tab, Modifiers::NONE);
        }
        key_frame(&ctx, &mut canvas, &mut project, Key::Enter, Modifiers::NONE);
        assert_eq!(project.graph.node(to).unwrap().inputs.get("a"), Some(&from));
        key_frame(
            &ctx,
            &mut canvas,
            &mut project,
            Key::Delete,
            Modifiers::NONE,
        );
        assert!(project.graph.node(from).is_some());
        assert!(!project.graph.node(to).unwrap().inputs.contains_key("a"));
        assert_eq!(canvas.keyboard_ports.focus, Some(Socket::Input(to, "a")));
    }

    fn pointer_frame(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        events: Vec<egui::Event>,
    ) -> super::super::CanvasOutcome {
        let mut outcome = super::super::CanvasOutcome::default();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900., 550.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    outcome = canvas.show(ui, project, None, false);
                });
            },
        );
        outcome
    }


    // Use the same RawInput path as the desktop canvas, not a direct set edit.
    fn click_fold(
        ctx: &egui::Context,
        canvas: &mut GraphCanvas,
        project: &mut Project,
        node: NodeId,
    ) {
        let card = Rect::from_min_size(
            super::super::to_screen(
                project.graph.node(node).unwrap().position,
                canvas.last_rect.unwrap(),
                project.pan,
                project.zoom,
            ),
            egui::vec2(WIDTH, 43.) * project.zoom,
        );
        let pos = super::super::fold_button_rect(card, project.zoom).center();
        pointer_frame(
            ctx,
            canvas,
            project,
            vec![egui::Event::PointerMoved(pos)],
        );
        for pressed in [true, false] {
            let out = pointer_frame(
                ctx,
                canvas,
                project,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            );
            assert!(out.add_at.is_none() && out.delete.is_none() && out.error.is_none());
            assert!(!out.duplicate && !out.toggle_off && !out.bake && !out.unbake);
            assert!(out.drop_wire.is_none() && out.help.is_none());
        }
        pointer_frame(ctx, canvas, project, vec![]);
    }

    #[test]
    fn fold_disclosure_roundtrip_preserves_fanout_selection_and_anchors() {
        let (mut graph, from, to) = fixture();
        let other = graph.add(NodeKind::Add, [450., 230.]).unwrap();
        graph.connect(from, to, "a").unwrap();
        graph.connect(from, to, "b").unwrap();
        graph.connect(from, other, "a").unwrap();
        graph
            .node_mut(other)
            .unwrap()
            .params
            .insert("b".into(), 7.);
        let before = graph.clone();
        for zoom in [0.75, 1.] {
            let mut project = Project::new("fold operation", graph.clone());
            project.pan = [0., 0.];
            project.zoom = zoom;
            let ctx = egui::Context::default();
            let mut canvas = GraphCanvas::default();
            canvas.selected.extend([from, other]);
            let selection = canvas.selected.clone();
            pointer_frame(&ctx, &mut canvas, &mut project, vec![]);
            pointer_frame(&ctx, &mut canvas, &mut project, vec![]);
            let rect = canvas.last_rect.unwrap();
            let ports = sockets(&project.graph);
            let anchors = |project: &Project, folded: &BTreeSet<NodeId>| {
                ports
                    .iter()
                    .map(|socket| socket.anchor(project, rect, folded).unwrap())
                    .collect::<Vec<_>>()
            };
            let expanded = anchors(&project, &canvas.folded);
            for _ in 0..3 {
                click_fold(&ctx, &mut canvas, &mut project, from);
                click_fold(&ctx, &mut canvas, &mut project, to);
                assert_eq!(canvas.folded, BTreeSet::from([from, to]));
                assert_eq!(canvas.selected, selection);
                assert_eq!(project.graph, before);
                assert_eq!(sockets(&project.graph), ports);
                assert_ne!(anchors(&project, &canvas.folded), expanded);
                for key in ["a", "b"] {
                    let anchor = Socket::Input(to, key)
                        .anchor(&project, rect, &canvas.folded)
                        .unwrap();
                    let target = super::super::nearest_wire_target(
                        &project,
                        rect,
                        anchor,
                        nodes::model::DataType::Number,
                        &BTreeSet::new(),
                        &canvas.folded,
                    )
                    .unwrap();
                    assert_eq!((target.node, target.key), (to, key));
                }
                click_fold(&ctx, &mut canvas, &mut project, to);
                click_fold(&ctx, &mut canvas, &mut project, from);
                assert!(canvas.folded.is_empty());
                assert_eq!(anchors(&project, &canvas.folded), expanded);
                assert_eq!(canvas.selected, selection);
                assert_eq!(project.graph, before);
            }
        }
    }

    #[test]
    fn fold_disclosure_does_not_move_ports_during_pending_wire() {
        let (graph, from, to) = fixture();
        let mut project = Project::new("pending wire", graph);
        project.pan = [0., 0.];
        project.zoom = 1.;
        let mut canvas = GraphCanvas::default();
        let ctx = egui::Context::default();
        canvas.selected.insert(from);
        canvas.connecting = Some(from);
        pointer_frame(&ctx, &mut canvas, &mut project, vec![]);
        pointer_frame(&ctx, &mut canvas, &mut project, vec![]);
        let before = project.graph.clone();
        click_fold(&ctx, &mut canvas, &mut project, to);
        assert!(canvas.folded.is_empty());
        assert_eq!(project.graph, before);
    }

    #[test]
    fn fold_disclosure_keeps_tagged_named_outputs_in_declaration_order() {
        use nodes::multi_port::{X_PORT, Y_PORT, Z_PORT};

        let mut graph = Graph::default();
        let point = graph.add(NodeKind::Point, [30., 40.]).unwrap();
        let targets = [
            graph.add(NodeKind::Add, [450., 40.]).unwrap(),
            graph.add(NodeKind::Add, [450., 200.]).unwrap(),
            graph.add(NodeKind::Add, [450., 360.]).unwrap(),
        ];
        let mut document = PortProject::from_legacy(Project::new("named fold", graph)).unwrap();
        document.project.pan = [0., 0.];
        document.project.zoom = 1.;
        let sources = [X_PORT, Y_PORT, Z_PORT].map(|port| PortRef { node: point, port });
        for (source, target) in sources.into_iter().zip(targets) {
            document.connect(source, target, "a").unwrap();
        }
        let ctx = egui::Context::default();
        let mut canvas = GraphCanvas::default();
        canvas.selected.insert(point);
        pointer_frame(&ctx, &mut canvas, &mut document.project, vec![]);
        pointer_frame(&ctx, &mut canvas, &mut document.project, vec![]);
        let before = document.clone();
        let rect = canvas.last_rect.unwrap();
        let ports = sockets(&document);
        let anchors = |document: &PortProject, folded: &BTreeSet<NodeId>| {
            sources.map(|source| {
                Socket::Output(source)
                    .anchor_for(document, &document.project, rect, folded)
                    .unwrap()
            })
        };
        let expanded = anchors(&document, &canvas.folded);
        click_fold(&ctx, &mut canvas, &mut document.project, point);
        assert!(canvas.folded.contains(&point));
        assert_eq!(canvas.selected, BTreeSet::from([point]));
        assert_eq!(document, before);
        assert_eq!(sockets(&document), ports);
        let compact = anchors(&document, &canvas.folded);
        assert_ne!(compact, expanded);
        for (index, anchor) in compact.iter().enumerate() {
            for other in &compact[index + 1..] {
                assert!(anchor.y < other.y);
                assert!(!output_hit_rect(*anchor, 1.).intersects(output_hit_rect(*other, 1.)));
            }
            assert_eq!(document.wires[index].from, sources[index]);
        }
        click_fold(&ctx, &mut canvas, &mut document.project, point);
        assert!(canvas.folded.is_empty());
        assert_eq!(anchors(&document, &canvas.folded), expanded);
        assert_eq!(document, before);
    }

    #[test]
    fn normal_canvas_flags_target_exact_node_and_route_existing_actions() {
        let (graph, from, to) = fixture();
        let mut project = Project::new("flags", graph);
        project.pan = [0., 0.];
        let mut canvas = GraphCanvas::default();
        let ctx = egui::Context::default();
        pointer_frame(&ctx, &mut canvas, &mut project, vec![]);
        let rect = canvas.last_rect.unwrap();
        let node = project.graph.node(from).unwrap();
        let card = Rect::from_min_size(
            super::super::to_screen(node.position, rect, project.pan, project.zoom),
            egui::vec2(WIDTH, 43.) * project.zoom,
        );
        let preview_before = node.preview;
        let mut click = |flag: NodeFlag| {
            let pos = flag.rect(card, 1.).center();
            pointer_frame(
                &ctx,
                &mut canvas,
                &mut project,
                vec![egui::Event::PointerMoved(pos)],
            );
            for pressed in [true, false] {
                let outcome = pointer_frame(
                    &ctx,
                    &mut canvas,
                    &mut project,
                    vec![egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }],
                );
                if !pressed {
                    return outcome;
                }
            }
            unreachable!()
        };
        let preview = click(NodeFlag::Preview);
        assert!(!preview.toggle_off && !preview.bake && !preview.unbake);
        assert!(click(NodeFlag::Disabled).toggle_off);
        assert!(click(NodeFlag::Fixed).bake);
        assert_ne!(project.graph.node(from).unwrap().preview, preview_before);
        assert_eq!(canvas.selected.iter().copied().collect::<Vec<_>>(), [from]);
        assert!(project.graph.node(to).is_some());
    }
}
