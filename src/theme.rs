use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, RichText, Stroke, TextStyle,
    Visuals,
};
#[cfg(not(test))]
use std::sync::atomic::{AtomicU8, Ordering};

// Light-theme values. Files that do not read the mode (and the light branch of the
// `pick` helpers below) use these directly.
pub const INK: Color32 = Color32::from_rgb(35, 52, 57);
pub const MUTED: Color32 = Color32::from_rgb(83, 99, 104);
pub const TEAL: Color32 = Color32::from_rgb(21, 108, 94);
pub const TEAL_PALE: Color32 = Color32::from_rgb(220, 239, 231);
pub const LINE: Color32 = Color32::from_rgb(124, 143, 128);
pub const CANVAS: Color32 = Color32::from_rgb(240, 243, 245);
pub const ERROR: Color32 = Color32::from_rgb(159, 52, 49);

/// Visual themes. `Melt` (the Melt 3D look) is the default; the older dark and light
/// themes stay selectable in the 表示 menu and are kept in the settings file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Melt,
    Dark,
    Light,
    Oled,
    HighContrast,
}

impl Mode {
    pub const ALL: [Mode; 5] = [
        Mode::Melt,
        Mode::Dark,
        Mode::Light,
        Mode::Oled,
        Mode::HighContrast,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Mode::Melt => "Melt（標準）",
            Mode::Dark => "ダーク（従来）",
            Mode::Light => "ライト",
            Mode::Oled => "OLED ダーク",
            Mode::HighContrast => "ハイコントラスト",
        }
    }
    /// The value after `theme=` in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Melt => "melt",
            Mode::Dark => "dark",
            Mode::Light => "light",
            Mode::Oled => "oled",
            Mode::HighContrast => "high-contrast",
        }
    }
    pub fn parse(text: &str) -> Option<Mode> {
        match text.trim().strip_prefix("theme=").unwrap_or(text.trim()) {
            "melt" => Some(Mode::Melt),
            "dark" => Some(Mode::Dark),
            "light" => Some(Mode::Light),
            "oled" => Some(Mode::Oled),
            "high-contrast" => Some(Mode::HighContrast),
            _ => None,
        }
    }
    fn code(self) -> u8 {
        match self {
            Mode::Melt => 0,
            Mode::Dark => 1,
            Mode::Light => 2,
            Mode::Oled => 3,
            Mode::HighContrast => 4,
        }
    }
}

#[cfg(not(test))]
static MODE: AtomicU8 = AtomicU8::new(0);

// Test fixtures create independent egui contexts on parallel harness threads.
// Their selected palette must not leak into another fixture's token lookups.
#[cfg(test)]
thread_local! {
    static MODE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

pub fn set_mode(mode: Mode) {
    #[cfg(not(test))]
    MODE.store(mode.code(), Ordering::Relaxed);
    #[cfg(test)]
    MODE.set(mode.code());
}
pub fn mode() -> Mode {
    #[cfg(not(test))]
    let code = MODE.load(Ordering::Relaxed);
    #[cfg(test)]
    let code = MODE.get();
    match code {
        1 => Mode::Dark,
        2 => Mode::Light,
        3 => Mode::Oled,
        4 => Mode::HighContrast,
        _ => Mode::Melt,
    }
}
/// True for every dark theme.
pub fn is_dark() -> bool {
    mode() != Mode::Light
}
pub fn is_melt() -> bool {
    mode() == Mode::Melt
}
fn pick(light: Color32, dark: Color32) -> Color32 {
    if is_dark() { dark } else { light }
}
/// Like `pick`, with a third value for the Melt theme.
fn pick3(light: Color32, dark: Color32, melt: Color32) -> Color32 {
    match mode() {
        Mode::Melt => melt,
        Mode::Dark | Mode::Oled | Mode::HighContrast => dark,
        Mode::Light => light,
    }
}
const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

// Melt: graphite surfaces from recessed fields to raised controls.
// Green remains reserved for actions, selections and the brand.
pub const MELT_PANEL_DARK: Color32 = c(23, 24, 26);
pub const MELT_PANEL: Color32 = c(32, 33, 36);
pub const MELT_CARD: Color32 = c(43, 45, 48);
pub const MELT_HOVER: Color32 = c(59, 62, 67);
pub const MELT_BORDER: Color32 = c(119, 123, 131);
pub const MELT_TEXT: Color32 = c(230, 231, 234);
pub const MELT_DIM: Color32 = c(180, 183, 189);
pub const MELT_ACCENT: Color32 = c(112, 202, 155);
pub const MELT_ACCENT_SOFT: Color32 = c(37, 73, 57);
pub const MELT_ERROR: Color32 = c(245, 146, 150);
pub const MELT_FOCUS: Color32 = c(209, 235, 221);
pub const BTN_FILL: Color32 = c(48, 50, 54);
pub const BTN_EDGE: Color32 = c(76, 80, 85);
pub const BTN_DOWN: Color32 = c(31, 32, 35);
pub const BTN_ON_EDGE: Color32 = c(93, 186, 139);
const MELT_TOOLBAR: Color32 = c(37, 38, 41);
const MELT_WORKSPACE: Color32 = c(28, 29, 32);
const MELT_RECESS: Color32 = c(19, 20, 22);
const MELT_WINDOW: Color32 = c(39, 40, 43);
const MELT_RULE: Color32 = c(59, 61, 65);
const MELT_OFF: Color32 = c(35, 36, 39);
const MELT_STATUS: Color32 = c(26, 27, 30);
const MELT_DOT: Color32 = c(51, 53, 57);
const MELT_WIRE: Color32 = c(121, 125, 133);
pub const BTN_HOT: Color32 = MELT_HOVER;
pub const BTN_ON: Color32 = MELT_ACCENT_SOFT;

/// Body text on the current surfaces.
pub fn ink() -> Color32 {
    match mode() {
        Mode::Oled => c(240, 240, 240),
        Mode::HighContrast => Color32::WHITE,
        _ => pick3(INK, c(218, 228, 224), MELT_TEXT),
    }
}
pub fn muted() -> Color32 {
    match mode() {
        Mode::Oled => c(180, 180, 180),
        Mode::HighContrast => c(224, 224, 224),
        _ => pick3(MUTED, c(169, 183, 183), MELT_DIM),
    }
}
pub fn teal() -> Color32 {
    match mode() {
        Mode::Oled => c(91, 210, 157),
        Mode::HighContrast => c(116, 220, 255),
        _ => pick3(TEAL, c(96, 200, 174), MELT_ACCENT),
    }
}
/// Rectangle selection that will take fully-contained nodes (left-to-right).
pub fn box_select_contains() -> Color32 {
    match mode() {
        Mode::Oled => c(91, 210, 157),
        Mode::HighContrast => c(0, 255, 198),
        _ => pick3(TEAL, c(96, 200, 174), MELT_ACCENT),
    }
}
/// Rectangle selection that will take crossing nodes (right-to-left).
pub fn box_select_intersects() -> Color32 {
    match mode() {
        Mode::Oled => c(245, 196, 92),
        Mode::HighContrast => c(255, 214, 92),
        Mode::Light => c(158, 98, 12),
        _ => c(226, 168, 74),
    }
}
pub fn line() -> Color32 {
    match mode() {
        Mode::Oled => c(75, 75, 80),
        Mode::HighContrast => c(180, 180, 180),
        _ => pick3(LINE, c(119, 133, 136), MELT_RULE),
    }
}
pub fn canvas_bg() -> Color32 {
    match mode() {
        Mode::Oled => Color32::BLACK,
        Mode::HighContrast => Color32::BLACK,
        _ => pick3(CANVAS, c(22, 26, 28), MELT_PANEL_DARK),
    }
}
pub fn grid_dot() -> Color32 {
    match mode() {
        Mode::Oled => c(38, 38, 42),
        Mode::HighContrast => c(78, 78, 78),
        _ => pick3(c(205, 214, 207), c(52, 60, 62), MELT_DOT),
    }
}
pub fn panel_bg() -> Color32 {
    match mode() {
        Mode::Oled => c(12, 12, 14),
        Mode::HighContrast => c(16, 16, 16),
        _ => pick3(c(249, 251, 247), c(30, 35, 37), MELT_PANEL),
    }
}
pub fn workspace_bg() -> Color32 {
    match mode() {
        Mode::Oled => c(12, 12, 14),
        Mode::HighContrast => c(16, 16, 16),
        _ => pick3(c(251, 253, 249), c(32, 37, 39), MELT_WORKSPACE),
    }
}
pub fn toolbar_bg() -> Color32 {
    match mode() {
        Mode::Oled => c(18, 18, 20),
        Mode::HighContrast => c(24, 24, 24),
        _ => pick3(c(253, 254, 250), c(36, 41, 43), MELT_TOOLBAR),
    }
}
pub fn status_bg() -> Color32 {
    match mode() {
        Mode::Oled => Color32::BLACK,
        Mode::HighContrast => Color32::BLACK,
        _ => pick3(c(237, 242, 234), c(24, 28, 30), MELT_STATUS),
    }
}
pub fn card_bg() -> Color32 {
    match mode() {
        Mode::Oled => c(24, 24, 27),
        Mode::HighContrast => c(32, 32, 32),
        _ => pick3(c(253, 254, 251), c(41, 47, 49), MELT_CARD),
    }
}
pub fn card_off_bg() -> Color32 {
    match mode() {
        Mode::Oled => c(16, 16, 18),
        Mode::HighContrast => c(20, 20, 20),
        _ => pick3(c(234, 236, 232), c(31, 35, 37), MELT_OFF),
    }
}
pub fn card_border() -> Color32 {
    match mode() {
        Mode::Oled => c(90, 90, 96),
        Mode::HighContrast => c(200, 200, 200),
        _ => pick3(c(124, 143, 128), c(121, 136, 138), MELT_BORDER),
    }
}
pub fn wire_idle() -> Color32 {
    match mode() {
        Mode::Oled => c(145, 145, 153),
        Mode::HighContrast => c(220, 220, 220),
        _ => pick3(c(156, 180, 169), c(108, 136, 126), MELT_WIRE),
    }
}
pub fn error() -> Color32 {
    match mode() {
        Mode::Oled => c(255, 148, 155),
        Mode::HighContrast => c(255, 178, 126),
        _ => pick3(ERROR, c(255, 168, 155), MELT_ERROR),
    }
}
pub fn error_fill() -> Color32 {
    match mode() {
        Mode::Oled => c(55, 24, 30),
        Mode::HighContrast => c(65, 30, 18),
        _ => pick3(c(252, 231, 224), c(78, 46, 42), c(72, 38, 42)),
    }
}
/// Background of a success toast (same value in every theme).
pub fn success_fill() -> Color32 {
    c(32, 66, 53)
}
/// Text on `success_fill`.
pub fn on_success() -> Color32 {
    Color32::WHITE
}
/// Memo (sticky note) surface and edge.
pub fn note_fill() -> Color32 {
    if is_dark() {
        c(72, 66, 42)
    } else {
        c(255, 248, 214)
    }
}
pub fn note_border() -> Color32 {
    c(226, 206, 140)
}

pub fn configure(ctx: &egui::Context, mode: Mode) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "morphlet-jp".into(),
        FontData::from_static(include_bytes!("../assets/MorphletJP.ttf")).into(),
    );
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .push("morphlet-jp".into());
    }
    ctx.set_fonts(fonts);
    set_mode(mode);
    apply_style(ctx);
}

/// The preference belongs to this egui context, not a global or a project.
pub fn reduce_motion(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(egui::Id::new("reduce_motion")))
        .unwrap_or(false)
}

pub fn set_reduce_motion(ctx: &egui::Context, enabled: bool) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("reduce_motion"), enabled));
    let mut style = (*ctx.style()).clone();
    apply_motion_preference(ctx, &mut style);
    ctx.set_style(style);
}

fn apply_motion_preference(ctx: &egui::Context, style: &mut egui::Style) {
    style.animation_time = if reduce_motion(ctx) { 0.0 } else { 0.12 };
}

/// Duration in seconds for a small UI transition; zero when "動きを減らす" is on,
/// so the value jumps to its target on the next frame.
pub fn motion_secs(ctx: &egui::Context, secs: f32) -> f32 {
    if reduce_motion(ctx) { 0.0 } else { secs }
}

/// Re-applies colours and spacing for the current mode. Called again when the toggle changes.
pub fn apply_style(ctx: &egui::Context) {
    if is_melt() {
        apply_melt(ctx);
        return;
    }
    if matches!(mode(), Mode::Oled | Mode::HighContrast) {
        apply_accessible_dark(ctx);
        return;
    }
    let dark = is_dark();
    let mut style = (*ctx.style()).clone();
    style.visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    style.visuals.panel_fill = pick(
        Color32::from_rgb(253, 253, 250),
        Color32::from_rgb(28, 32, 34),
    );
    style.visuals.window_fill = pick(
        Color32::from_rgb(253, 253, 250),
        Color32::from_rgb(34, 39, 41),
    );
    style.visuals.extreme_bg_color = pick(
        Color32::from_rgb(241, 244, 239),
        Color32::from_rgb(20, 24, 26),
    );
    style.visuals.faint_bg_color = pick(
        Color32::from_rgb(243, 246, 241),
        Color32::from_rgb(30, 35, 37),
    );
    style.visuals.override_text_color = Some(ink());
    style.visuals.hyperlink_color = teal();
    style.visuals.window_stroke = Stroke::new(1.0_f32, card_border());
    // Preserve enabled/disabled semantics, while using explicit text tokens.
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, muted());
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, ink());
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, ink());
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, ink());
    style.visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, ink());
    style.visuals.selection.bg_fill = pick(TEAL_PALE, Color32::from_rgb(28, 76, 66));
    style.visuals.selection.stroke = Stroke::new(1.0_f32, teal());
    let idle = pick(
        Color32::from_rgb(240, 244, 239),
        Color32::from_rgb(45, 52, 54),
    );
    let hover = pick(TEAL_PALE, Color32::from_rgb(40, 68, 62));
    style.visuals.widgets.inactive.bg_fill = idle;
    style.visuals.widgets.inactive.weak_bg_fill = idle;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, card_border());
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, card_border());
    style.visuals.widgets.noninteractive.bg_fill = card_off_bg();
    style.visuals.widgets.noninteractive.weak_bg_fill = card_off_bg();
    style.visuals.widgets.hovered.bg_fill = hover;
    style.visuals.widgets.hovered.weak_bg_fill = hover;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, teal());
    style.visuals.widgets.active.bg_fill = hover;
    style.visuals.widgets.open.bg_fill = hover;
    style.visuals.widgets.open.weak_bg_fill = hover;
    style.visuals.widgets.active.bg_stroke = Stroke::new(2.0_f32, teal());
    style.visuals.widgets.open.bg_stroke = Stroke::new(2.0_f32, teal());
    style.visuals.window_corner_radius = egui::CornerRadius::same(12);
    style.visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(6);
    style.visuals.widgets.active.corner_radius = egui::CornerRadius::same(6);
    apply_shared_layout(&mut style);
    apply_motion_preference(ctx, &mut style);
    ctx.set_style(style);
}

/// Flat, high-legibility dark surfaces. Uses the same semantic tokens as the canvas.
fn apply_accessible_dark(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let high = mode() == Mode::HighContrast;
    let mut v = Visuals::dark();
    v.panel_fill = panel_bg();
    v.window_fill = panel_bg();
    v.extreme_bg_color = canvas_bg();
    v.faint_bg_color = card_bg();
    v.override_text_color = Some(ink());
    v.hyperlink_color = teal();
    v.selection.bg_fill = c(24, 65, 78);
    v.selection.stroke = Stroke::new(2.0_f32, teal());
    v.window_stroke = Stroke::new(1.0_f32, line());
    v.window_corner_radius = egui::CornerRadius::same(8);
    v.menu_corner_radius = egui::CornerRadius::same(6);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = egui::CornerRadius::same(5);
        w.expansion = 0.0;
        w.bg_fill = card_bg();
        w.weak_bg_fill = card_bg();
        w.bg_stroke = Stroke::new(1.0_f32, line());
        w.fg_stroke = Stroke::new(1.0_f32, ink());
    }
    for w in [
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.bg_fill = c(42, 48, 52);
        w.weak_bg_fill = w.bg_fill;
        w.bg_stroke = Stroke::new(2.0_f32, teal());
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, muted());
    v.window_shadow = egui::Shadow::NONE;
    v.popup_shadow = egui::Shadow::NONE;
    style.visuals = v;
    apply_shared_layout(&mut style);
    if high {
        style.spacing.interact_size = egui::vec2(40.0, 30.0);
        style
            .text_styles
            .insert(TextStyle::Body, FontId::proportional(14.0));
        style
            .text_styles
            .insert(TextStyle::Button, FontId::proportional(14.0));
        style.text_styles.insert(
            TextStyle::Small,
            FontId::proportional(SMALL_TEXT_SIZE + 1.0),
        );
    }
    apply_motion_preference(ctx, &mut style);
    ctx.set_style(style);
}

/// Keep keyboard focus and active controls distinct from neutral hover feedback.
fn apply_melt(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut v = Visuals::dark();
    v.panel_fill = MELT_PANEL;
    v.window_fill = MELT_WINDOW;
    v.extreme_bg_color = MELT_RECESS;
    v.text_edit_bg_color = Some(MELT_RECESS);
    v.text_cursor.stroke = Stroke::new(1.5_f32, MELT_FOCUS);
    v.weak_text_color = Some(MELT_DIM);
    v.error_fg_color = MELT_ERROR;
    v.faint_bg_color = MELT_CARD;
    v.override_text_color = Some(MELT_TEXT);
    v.selection.bg_fill = MELT_ACCENT_SOFT;
    v.selection.stroke = Stroke::new(1.5_f32, MELT_ACCENT);
    v.hyperlink_color = MELT_ACCENT;
    v.window_corner_radius = egui::CornerRadius::same(8);
    v.menu_corner_radius = egui::CornerRadius::same(6);
    v.window_stroke = Stroke::new(1.0_f32, BTN_EDGE);
    v.window_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    v.popup_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_black_alpha(110),
    };
    let round = egui::CornerRadius::same(6);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = round;
        w.fg_stroke = Stroke::new(1.0_f32, MELT_TEXT);
        w.expansion = 0.0;
    }
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, MELT_DIM);
    v.widgets.noninteractive.bg_fill = MELT_PANEL;
    v.widgets.noninteractive.weak_bg_fill = MELT_PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, MELT_RULE);
    v.widgets.inactive.bg_fill = MELT_CARD;
    v.widgets.inactive.weak_bg_fill = BTN_FILL;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BTN_EDGE);
    v.widgets.hovered.bg_fill = MELT_HOVER;
    v.widgets.hovered.weak_bg_fill = BTN_HOT;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, MELT_BORDER);
    v.widgets.active.bg_fill = MELT_ACCENT_SOFT;
    v.widgets.active.weak_bg_fill = BTN_DOWN;
    v.widgets.active.bg_stroke = Stroke::new(1.5_f32, MELT_ACCENT);
    v.widgets.open.bg_fill = MELT_ACCENT_SOFT;
    v.widgets.open.weak_bg_fill = BTN_ON;
    v.widgets.open.bg_stroke = Stroke::new(1.5_f32, BTN_ON_EDGE);
    style.visuals = v;
    apply_shared_layout(&mut style);
    apply_motion_preference(ctx, &mut style);
    ctx.set_style(style);
}

// Shared geometry keeps control positions independent of the active colour theme.
// Explicitly reset every layout field we own, rather than inheriting the previous
// theme's values. Do not reset user zoom, fonts or other context preferences.
const SMALL_TEXT_SIZE: f32 = 12.0;

fn apply_shared_layout(style: &mut egui::Style) {
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(10.0, 5.0);
    style.spacing.interact_size = egui::vec2(40.0, 26.0);
    style.spacing.slider_width = 120.0;
    style.spacing.menu_margin = egui::Margin::same(6);
    style.animation_time = 0.12;
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(13.0));
    style
        .text_styles
        .insert(TextStyle::Small, FontId::proportional(SMALL_TEXT_SIZE));
    style
        .text_styles
        .insert(TextStyle::Heading, FontId::proportional(18.0));
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .size(if mode() == Mode::HighContrast {
            SMALL_TEXT_SIZE + 1.0
        } else {
            SMALL_TEXT_SIZE
        })
        .color(muted())
}

/// Category colour, used for the card header tint, the pill and the library labels.
pub fn category_color(category: &str) -> Color32 {
    // (light, dark, melt): the Melt column stays readable on the canvas.
    let (light, dark, melt) = match category {
        "数値" => ((138, 91, 25), (226, 176, 91), (250, 200, 110)),
        "曲線" => ((40, 99, 166), (124, 185, 247), (120, 190, 255)),
        "精密曲面" => ((30, 106, 137), (113, 198, 230), (74, 163, 216)),
        "立体" => ((16, 113, 94), (92, 204, 173), (120, 214, 150)),
        "変形" => ((112, 73, 166), (195, 157, 244), (192, 152, 246)),
        "配列" => ((155, 83, 47), (246, 163, 116), (246, 150, 108)),
        "データ" => ((75, 96, 127), (166, 187, 216), (160, 184, 214)),
        "物理" => ((20, 110, 120), (96, 205, 214), (96, 208, 220)),
        "機構" => ((116, 78, 26), (240, 188, 107), (222, 163, 80)),
        "Gコード" => ((166, 84, 36), (244, 164, 112), (246, 150, 92)),
        _ => ((45, 104, 94), (133, 201, 184), (130, 206, 184)),
    };
    pick3(
        c(light.0, light.1, light.2),
        c(dark.0, dark.1, dark.2),
        c(melt.0, melt.1, melt.2),
    )
}

/// Port colors describe the data type, not the component category. The tooltip also
/// spells the type out, so connections never rely on color alone.
pub fn port_color(kind: nodes::model::DataType) -> Color32 {
    use nodes::model::DataType::*;
    // Tuned so that every pair of distinct types stays apart (CIE76 ΔE >= 10) for normal
    // vision and under protanopia and deuteranopia; see `port_colors_stay_distinct_*`.
    let (light, dark, melt) = match kind {
        Number => ((161, 110, 41), (223, 171, 66), (246, 188, 81)),
        Point => ((126, 29, 80), (245, 170, 210), (255, 169, 213)),
        Curve => ((5, 71, 145), (72, 181, 255), (161, 206, 255)),
        Surface => ((71, 117, 144), (152, 229, 255), (26, 132, 182)),
        Solid | Brep => ((21, 83, 126), (128, 200, 249), (148, 162, 213)),
        Cage => ((130, 111, 185), (183, 147, 202), (175, 169, 255)),
        Mesh => ((55, 113, 78), (76, 198, 149), (91, 195, 123)),
        Geometry | DisplayGeometry => ((116, 88, 195), (166, 128, 211), (150, 129, 227)),
        Any => ((102, 118, 119), (151, 159, 164), (175, 182, 168)),
        Gcode => ((133, 59, 18), (222, 163, 99), (221, 142, 73)),
        Plane => ((55, 60, 180), (125, 140, 255), (125, 130, 255)),
    };
    pick3(
        c(light.0, light.1, light.2),
        c(dark.0, dark.1, dark.2),
        c(melt.0, melt.1, melt.2),
    )
}

fn pill_fill(color: Color32) -> Color32 {
    // These fills sit beneath ten-point labels. Keep the accent legible
    // on the lighter graphite window without changing semantic port colors.
    color.gamma_multiply(if is_melt() { 0.09 } else { 0.13 })
}

pub fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(pill_fill(color))
        .corner_radius(5)
        .inner_margin(egui::Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).color(color));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color32) -> f64 {
        fn linear(channel: u8) -> f64 {
            let value = f64::from(channel) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    }

    fn contrast(foreground: Color32, background: Color32) -> f64 {
        let a = luminance(foreground);
        let b = luminance(background);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn simultaneous_egui_fixtures_keep_their_own_palette() {
        use std::sync::Barrier;

        let melt_configured = Barrier::new(2);
        let dark_configured = Barrier::new(2);
        std::thread::scope(|scope| {
            let melt = scope.spawn(|| {
                let ctx = egui::Context::default();
                configure(&ctx, Mode::Melt);
                melt_configured.wait();
                dark_configured.wait();
                (mode(), muted())
            });
            let dark = scope.spawn(|| {
                let ctx = egui::Context::default();
                melt_configured.wait();
                configure(&ctx, Mode::Dark);
                dark_configured.wait();
                (mode(), muted())
            });
            assert_eq!(dark.join().unwrap(), (Mode::Dark, c(169, 183, 183)));
            assert_eq!(melt.join().unwrap(), (Mode::Melt, MELT_DIM));
        });
    }

    #[test]
    fn melt_text_tokens_have_normal_text_contrast() {
        for (text, surface) in [
            (MELT_TEXT, MELT_PANEL),
            (MELT_TEXT, MELT_CARD),
            (MELT_TEXT, MELT_ACCENT_SOFT),
            (Color32::WHITE, BTN_ON),
            (MELT_DIM, MELT_CARD),
            (MELT_ERROR, c(72, 38, 42)),
        ] {
            assert!(contrast(text, surface) >= 4.5);
        }
    }

    #[test]
    fn melt_layers_and_control_states_survive_switching_from_high_contrast() {
        let ctx = egui::Context::default();
        configure(&ctx, Mode::HighContrast);
        set_mode(Mode::Melt);
        apply_style(&ctx);
        let style = ctx.style();
        let v = &style.visuals;
        let layers = [
            v.extreme_bg_color,
            canvas_bg(),
            workspace_bg(),
            panel_bg(),
            toolbar_bg(),
            v.window_fill,
            card_bg(),
            v.widgets.inactive.weak_bg_fill,
            v.widgets.hovered.weak_bg_fill,
        ];
        for pair in layers.windows(2) {
            assert!(luminance(pair[0]) < luminance(pair[1]), "{pair:?}");
        }
        for bg in layers.into_iter().chain([v.selection.bg_fill, BTN_ON]) {
            for fg in [ink(), muted(), teal()] {
                assert!(contrast(fg, bg) >= 4.5, "{fg:?} on {bg:?}");
            }
        }
        assert!(contrast(card_border(), card_bg()) >= 3.0);
        assert!(contrast(wire_idle(), canvas_bg()) >= 3.0);
        assert!(contrast(v.text_cursor.stroke.color, v.extreme_bg_color) >= 3.0);
        for state in [v.widgets.open, v.widgets.active] {
            assert!(state.bg_stroke.width > v.widgets.inactive.bg_stroke.width);
            assert!(contrast(state.bg_stroke.color, state.bg_fill) >= 3.0);
            assert!(contrast(state.fg_stroke.color, state.bg_fill) >= 4.5);
        }
    }

    #[test]
    fn precision_category_label_keeps_its_contrast_on_graphite_window() {
        let ctx = egui::Context::default();
        configure(&ctx, Mode::Melt);
        let background = ctx.style().visuals.window_fill;
        let label = category_color("精密曲面");
        let tint = pill_fill(label);
        let blend = |under: u8, over: u8| {
            let alpha = u16::from(tint.a());
            let channel = u16::from(over) + (u16::from(under) * (255 - alpha) + 127) / 255;
            u8::try_from(channel).unwrap()
        };
        let composite = c(
            blend(background.r(), tint.r()),
            blend(background.g(), tint.g()),
            blend(background.b(), tint.b()),
        );
        assert!(
            contrast(label, composite) >= 4.5,
            "{label:?} on {composite:?}"
        );
    }

    #[test]
    fn accessible_themes_keep_text_contrast_and_round_trip() {
        for m in Mode::ALL {
            assert_eq!(Mode::parse(m.key()), Some(m));
        }
        // Token contrast for the accessible palettes (literal values in the match arms).
        for (text, surface, floor) in [
            (c(240, 240, 240), c(12, 12, 14), 7.0),
            (c(180, 180, 180), c(24, 24, 27), 4.5),
            (c(91, 210, 157), c(24, 24, 27), 4.5),
            (c(255, 148, 155), c(55, 24, 30), 4.5),
            (Color32::WHITE, Color32::BLACK, 7.0),
            (c(224, 224, 224), c(32, 32, 32), 7.0),
            (c(116, 220, 255), c(32, 32, 32), 7.0),
            (c(255, 178, 126), c(65, 30, 18), 7.0),
        ] {
            assert!(contrast(text, surface) >= floor);
        }
    }

    // WCAG 2.x relative-luminance fixtures for semantic pairs. UI borders
    // require 3:1; body, muted, warning and disabled labels require 4.5:1.
    #[test]
    fn legacy_dark_light_contrast_fixtures() {
        for selected in [Mode::Dark, Mode::Light] {
            set_mode(selected);
            let ctx = egui::Context::default();
            apply_style(&ctx);
            let visuals = &ctx.style().visuals;
            for (label, foreground, background, minimum) in [
                ("body/panel", ink(), panel_bg(), 4.5),
                ("body/card", ink(), card_bg(), 4.5),
                ("muted/panel", muted(), panel_bg(), 4.5),
                ("disabled/card", muted(), card_off_bg(), 4.5),
                ("warning/banner", error(), error_fill(), 4.5),
                ("accent/card", teal(), card_bg(), 4.5),
                ("border/card", card_border(), card_bg(), 3.0),
                ("border/panel", card_border(), panel_bg(), 3.0),
                (
                    "widget/idle",
                    visuals.widgets.inactive.fg_stroke.color,
                    visuals.widgets.inactive.bg_fill,
                    4.5,
                ),
                (
                    "widget/hover",
                    visuals.widgets.hovered.fg_stroke.color,
                    visuals.widgets.hovered.bg_fill,
                    4.5,
                ),
            ] {
                let ratio = contrast(foreground, background);
                assert!(
                    ratio >= minimum,
                    "{selected:?} {label}: {ratio:.2}:1 below {minimum}:1"
                );
            }
            // Non-colour cues: active/open edges are thicker; noninteractive
            // surface remains distinct. Interaction semantics are unchanged.
            assert!(
                visuals.widgets.active.bg_stroke.width > visuals.widgets.inactive.bg_stroke.width
            );
            assert!(
                visuals.widgets.open.bg_stroke.width > visuals.widgets.inactive.bg_stroke.width
            );
            assert_ne!(
                visuals.widgets.noninteractive.bg_fill,
                visuals.widgets.inactive.bg_fill
            );
            assert_eq!(visuals.override_text_color, Some(ink()));
        }
    }

    #[test]
    fn full_strength_port_markers_contrast_with_card_and_canvas() {
        use nodes::model::DataType;

        let kinds = [
            DataType::Number,
            DataType::Point,
            DataType::Curve,
            DataType::Surface,
            DataType::Mesh,
            DataType::Brep,
            DataType::Geometry,
            DataType::Solid,
            DataType::DisplayGeometry,
            DataType::Cage,
            DataType::Any,
            DataType::Gcode,
            DataType::Plane,
        ];
        for mode in Mode::ALL {
            set_mode(mode);
            for kind in kinds {
                for background in [card_bg(), canvas_bg()] {
                    assert!(
                        contrast(port_color(kind), background) >= 3.0,
                        "{mode:?} {kind:?}"
                    );
                }
            }
        }
        set_mode(Mode::Melt);
    }

    /// Machado et al. (2009), severity 1.0 dichromacy, applied to linear RGB.
    const PROTAN: [[f64; 3]; 3] = [
        [0.152_286, 1.052_583, -0.204_868],
        [0.114_503, 0.786_281, 0.099_216],
        [-0.003_882, -0.048_116, 1.051_998],
    ];
    const DEUTAN: [[f64; 3]; 3] = [
        [0.367_322, 0.860_646, -0.227_968],
        [0.280_085, 0.672_501, 0.047_413],
        [-0.011_820, 0.042_940, 0.968_881],
    ];

    /// Normal, protanopic and deuteranopic CIELAB values of one colour.
    fn cvd_views(color: Color32) -> [[f64; 3]; 3] {
        let linear = [color.r(), color.g(), color.b()].map(|channel| {
            let value = f64::from(channel) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        });
        let simulate = |matrix: &[[f64; 3]; 3]| {
            std::array::from_fn(|row| {
                matrix[row]
                    .iter()
                    .zip(linear)
                    .map(|(weight, value)| weight * value)
                    .sum::<f64>()
            })
        };
        [linear, simulate(&PROTAN), simulate(&DEUTAN)].map(lab)
    }

    fn lab([r, g, b]: [f64; 3]) -> [f64; 3] {
        let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
        let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b;
        let z = (0.019_333_9 * r + 0.119_192_0 * g + 0.950_304_1 * b) / 1.088_83;
        let f = |t: f64| {
            if t > 0.008_856 {
                t.cbrt()
            } else {
                7.787 * t + 16.0 / 116.0
            }
        };
        let (fx, fy, fz) = (f(x), f(y), f(z));
        [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
    }

    fn delta_e(a: [f64; 3], b: [f64; 3]) -> f64 {
        a.iter()
            .zip(b)
            .map(|(p, q)| (p - q).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    #[test]
    fn port_colors_stay_distinct_under_red_green_color_vision_deficiency() {
        use nodes::model::DataType;

        // CIE76 distance, checked for normal vision and both red-green dichromacies.
        const MIN_DELTA_E: f64 = 10.0;
        let kinds = [
            DataType::Number,
            DataType::Point,
            DataType::Curve,
            DataType::Surface,
            DataType::Mesh,
            DataType::Brep,
            DataType::Geometry,
            DataType::Solid,
            DataType::DisplayGeometry,
            DataType::Cage,
            DataType::Any,
            DataType::Gcode,
            DataType::Plane,
        ];
        // Solid/Brep and Geometry/DisplayGeometry share one family colour on purpose.
        let shared_family = |a: DataType, b: DataType| {
            matches!(
                (a, b),
                (DataType::Solid, DataType::Brep)
                    | (DataType::Brep, DataType::Solid)
                    | (DataType::Geometry, DataType::DisplayGeometry)
                    | (DataType::DisplayGeometry, DataType::Geometry)
            )
        };
        for mode in Mode::ALL {
            set_mode(mode);
            for (i, &a) in kinds.iter().enumerate() {
                for &b in &kinds[i + 1..] {
                    let (ca, cb) = (port_color(a), port_color(b));
                    if shared_family(a, b) {
                        assert_eq!(ca, cb, "{mode:?} {a:?}/{b:?} should share a family colour");
                        continue;
                    }
                    assert_ne!(ca, cb, "{mode:?} {a:?} and {b:?} share a colour");
                    let (va, vb) = (cvd_views(ca), cvd_views(cb));
                    for (view, name) in ["normal", "protan", "deutan"].into_iter().enumerate() {
                        let distance = delta_e(va[view], vb[view]);
                        assert!(
                            distance >= MIN_DELTA_E,
                            "{mode:?} {a:?} vs {b:?} under {name}: dE {distance:.1} < {MIN_DELTA_E}"
                        );
                    }
                }
            }
        }
        set_mode(Mode::Melt);
    }

    #[test]
    fn reduce_motion_is_context_local_and_survives_every_theme() {
        let ctx = egui::Context::default();
        let other = egui::Context::default();
        set_reduce_motion(&ctx, true);
        assert!(!reduce_motion(&other));
        for mode in Mode::ALL {
            set_mode(mode);
            apply_style(&ctx);
            assert_eq!(ctx.style().animation_time, 0.0);
        }
        set_reduce_motion(&ctx, false);
        assert_eq!(ctx.style().animation_time, 0.12);
        set_mode(Mode::Melt);
    }

    #[test]
    fn motion_secs_is_zero_only_while_reduce_motion_is_on() {
        let ctx = egui::Context::default();
        assert_eq!(motion_secs(&ctx, 0.10), 0.10);
        set_reduce_motion(&ctx, true);
        assert_eq!(motion_secs(&ctx, 0.10), 0.0);
        assert_eq!(motion_secs(&ctx, 0.12), 0.0);
        set_reduce_motion(&ctx, false);
        assert_eq!(motion_secs(&ctx, 0.12), 0.12);
    }

    #[test]
    fn shared_layout_does_not_inherit_previous_theme_geometry() {
        let mut fresh = egui::Style::default();
        let mut previous = fresh.clone();
        previous.spacing.interact_size = egui::vec2(99.0, 99.0);
        previous.spacing.item_spacing = egui::vec2(1.0, 2.0);
        previous.spacing.button_padding = egui::vec2(1.0, 1.0);
        previous.spacing.slider_width = 999.0;
        previous.spacing.menu_margin = egui::Margin::same(20);
        previous.animation_time = 1.0;
        previous
            .text_styles
            .insert(TextStyle::Small, FontId::proportional(8.0));

        apply_shared_layout(&mut fresh);
        apply_shared_layout(&mut previous);

        assert_eq!(fresh.spacing.interact_size, previous.spacing.interact_size);
        assert_eq!(fresh.spacing.item_spacing, previous.spacing.item_spacing);
        assert_eq!(
            fresh.spacing.button_padding,
            previous.spacing.button_padding
        );
        assert_eq!(fresh.spacing.slider_width, previous.spacing.slider_width);
        assert_eq!(fresh.spacing.menu_margin, previous.spacing.menu_margin);
        assert_eq!(fresh.animation_time, previous.animation_time);
        assert_eq!(fresh.text_styles, previous.text_styles);
        assert_eq!(
            fresh.text_styles[&TextStyle::Small],
            FontId::proportional(SMALL_TEXT_SIZE)
        );
    }
}

/// Paint a noninteractive object label fully within the active viewport clip.
pub fn paint_hover_label(painter: &egui::Painter, at: egui::Pos2, text: &str) {
    let color = ink();
    let galley = painter.layout_no_wrap(text.to_owned(), egui::FontId::proportional(11.0), color);
    let clip = painter.clip_rect().shrink(2.0);
    let padding = egui::vec2(4.0, 3.0);
    let size = galley.size() + 2.0 * padding;
    let anchor = at + egui::vec2(12.0, -16.0);
    let Some(origin) = hover_label_origin(clip, anchor, size) else {
        return;
    };
    painter.rect_filled(egui::Rect::from_min_size(origin, size), 4, panel_bg());
    painter.galley(origin + padding, galley, color);
}

fn hover_label_origin(clip: egui::Rect, at: egui::Pos2, size: egui::Vec2) -> Option<egui::Pos2> {
    // Comparing widths can round differently from max - size. Check the
    // actual clamp bounds so even an almost fitting fractional clip is safe.
    let max = clip.max - size;
    (clip.min.is_finite()
        && max.is_finite()
        && at.is_finite()
        && clip.min.x <= max.x
        && clip.min.y <= max.y)
        .then(|| egui::pos2(at.x.clamp(clip.min.x, max.x), at.y.clamp(clip.min.y, max.y)))
}

#[cfg(test)]
#[test]
fn fractional_hover_label_fit_never_inverts_clamp_bounds() {
    let clip = egui::Rect::from_min_max(egui::pos2(0.02, 0.), egui::pos2(68.3, 30.)).shrink(2.);
    let almost = egui::vec2(clip.width(), 8.);
    assert!(clip.max.x - almost.x < clip.min.x);
    assert_eq!(hover_label_origin(clip, clip.min, almost), None);
    let fits = egui::vec2(20., 8.);
    assert_eq!(hover_label_origin(clip, clip.min, fits), Some(clip.min));
}

#[cfg(test)]
#[test]
fn hover_label_plate_stays_inside_clip_at_viewport_edges() {
    let context = egui::Context::default();
    let clip = egui::Rect::from_min_size(egui::pos2(27., 33.), egui::vec2(120., 58.));
    let result = context.run(egui::RawInput::default(), |ctx| {
        let painter = ctx
            .layer_painter(egui::LayerId::background())
            .with_clip_rect(clip);
        for point in [clip.left_top(), clip.right_bottom()] {
            paint_hover_label(&painter, point, "曲線・経路");
        }
        let tiny = egui::Rect::from_min_size(clip.min, egui::vec2(6., 6.));
        paint_hover_label(&painter.with_clip_rect(tiny), tiny.center(), "点");
    });
    let plates: Vec<_> = result
        .shapes
        .iter()
        .filter_map(|shape| {
            if let egui::Shape::Rect(r) = &shape.shape {
                Some(r.rect)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(plates.len(), 2);
    assert!(plates.iter().all(|r| clip.contains_rect(*r)));
}
