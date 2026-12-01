//! Inspector editor for the テキストパネル node. The text lives in `Node::script`.

use crate::theme;
use eframe::egui::{self, RichText};
use nodes::model::{Graph, NodeId};
use nodes::text_nodes::MAX_TEXT_BYTES;

pub fn panel_editor(ui: &mut egui::Ui, graph: &mut Graph, id: NodeId) {
    let Some(node) = graph.node_mut(id) else {
        return;
    };
    ui.add_space(6.);
    ui.label(RichText::new("文字列").strong());
    ui.label(theme::small(
        "枠に書いた文字が、つないだ先へそのまま流れます。「適用」か、枠の外をクリックすると反映されます。",
    ));
    let key = egui::Id::new(("text_panel_buffer", id));
    let (mut buffer, mut base): (String, String) = ui
        .data_mut(|d| d.get_temp::<(String, String)>(key))
        .unwrap_or_else(|| (node.script.clone(), node.script.clone()));
    if base != node.script {
        buffer = node.script.clone();
        base = node.script.clone();
    }
    let response = ui.add(
        egui::TextEdit::multiline(&mut buffer)
            .desired_rows(4)
            .desired_width(f32::INFINITY),
    );
    let too_long = buffer.len() > MAX_TEXT_BYTES;
    if too_long {
        ui.label(theme::small(format!(
            "上限 {MAX_TEXT_BYTES} バイトを超えています。短くしてから適用してください。"
        )));
    }
    let mut apply = response.lost_focus();
    if ui
        .add_enabled(!too_long, egui::Button::new("適用"))
        .clicked()
    {
        apply = true;
    }
    if apply && !too_long && buffer != node.script {
        node.script = buffer.clone();
        base = buffer.clone();
    }
    ui.data_mut(|d| d.insert_temp(key, (buffer, base)));
}
