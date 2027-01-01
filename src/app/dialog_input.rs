/// Give a field the keyboard and keep `pending` until it really holds it.
///
/// A window's first frame only measures its size: a focus request made there is
/// dropped, and everything typed right after opening the window was lost.
pub(super) fn focus_until_held(response: &eframe::egui::Response, pending: &mut bool) {
    if !*pending {
        return;
    }
    // Losing focus means it was held: Enter on the first frame after opening must submit,
    // not be undone by taking the focus back.
    if response.has_focus() || response.lost_focus() {
        *pending = false;
    } else {
        response.request_focus();
        response.ctx.request_repaint();
    }
}

/// True once when Escape should close this window: it is the front window, and nothing
/// above it (a question, a menu, a list) wants the key first.
pub(super) fn escape_closes(
    ctx: &eframe::egui::Context,
    window: Option<&eframe::egui::Response>,
) -> bool {
    use eframe::egui::{Key, Modifiers, Order, Popup};
    let Some(window) = window else {
        return false;
    };
    // Closed windows stay in egui's stacking order, so only visible ones count.
    let front = ctx.memory(|m| {
        m.top_modal_layer().is_none()
            && m.layer_ids()
                .filter(|l| l.order == Order::Middle && m.areas().is_visible(l))
                .last()
                == Some(window.layer_id)
    });
    front
        && !Popup::is_any_open(ctx)
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
}
