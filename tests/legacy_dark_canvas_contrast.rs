//! Source-token audit of the legacy Dark canvas and its adjacent controls.
//! No production UI or palette changes; this is not a pixel/GUI capture.

// Use the actual application palette without adding a module to src/theme.rs.
// Unused production helpers are expected in this independent test target.
#[allow(dead_code)]
#[path = "../src/theme.rs"]
mod theme;

use eframe::egui::{Color32, Context, Visuals};

type Pair = (&'static str, Color32, Color32, f64);

fn luminance(color: Color32) -> f64 {
    assert_eq!(color.a(), 255, "opaque source tokens only");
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

fn dark_context() -> Context {
    let ctx = Context::default();
    theme::set_mode(theme::Mode::Dark);
    theme::apply_style(&ctx);
    assert_eq!(theme::mode(), theme::Mode::Dark);
    ctx
}

fn audit(pairs: &[Pair], enforce: bool) {
    let mut below = Vec::new();
    for &(label, foreground, background, minimum) in pairs {
        let ratio = contrast(foreground, background);
        assert!(ratio.is_finite(), "{label}: non-finite ratio");
        println!("{label}: {ratio:.3}:1 (target {minimum}:1)");
        if ratio < minimum {
            below.push(label);
        }
    }
    println!("Below target: {below:?}");
    if enforce {
        assert!(below.is_empty(), "Below target: {below:?}");
    }
}

// The outer/inner sides of the actual canvas card and reroute outline, the
// minimap plate, and the actual idle egui widget stroke/fill tokens.
// The line/panel pair is a separator-token proxy, not a screenshot.
fn boundary_pairs(visuals: &Visuals) -> [Pair; 8] {
    [
        (
            "node outline / canvas",
            theme::card_border(),
            theme::canvas_bg(),
            3.0,
        ),
        (
            "node outline / card",
            theme::card_border(),
            theme::card_bg(),
            3.0,
        ),
        (
            "node outline / off card",
            theme::card_border(),
            theme::card_off_bg(),
            3.0,
        ),
        (
            "minimap outline / panel",
            theme::card_border(),
            theme::panel_bg(),
            3.0,
        ),
        (
            "separator token / panel",
            theme::line(),
            theme::panel_bg(),
            3.0,
        ),
        (
            "separator token / workspace",
            theme::line(),
            theme::workspace_bg(),
            3.0,
        ),
        (
            "idle control outline / weak fill",
            visuals.widgets.inactive.bg_stroke.color,
            visuals.widgets.inactive.weak_bg_fill,
            3.0,
        ),
        (
            "idle control outline / panel fill",
            visuals.widgets.inactive.bg_stroke.color,
            visuals.panel_fill,
            3.0,
        ),
    ]
}

#[test]
fn legacy_dark_contrast_oracle_sanity() {
    assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 1e-12);
    assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 1e-12);
}

#[test]
fn legacy_dark_text_and_selection() {
    let ctx = dark_context();
    let style = ctx.style();
    let visuals = &style.visuals;
    audit(
        &[
            (
            "canvas ink",
            theme::ink(),
            theme::canvas_bg(),
            4.5,
        ),
            (
            "workspace ink",
            theme::ink(),
            theme::workspace_bg(),
            4.5,
        ),
            (
            "toolbar ink",
            theme::ink(),
            theme::toolbar_bg(),
            4.5,
        ),
            (
            "status muted",
            theme::muted(),
            theme::status_bg(),
            4.5,
        ),
            (
            "off node label",
            theme::muted(),
            theme::card_off_bg(),
            4.5,
        ),
            (
            "card muted",
            theme::muted(),
            theme::card_bg(),
            4.5,
        ),
            (
            "linked label",
            theme::teal(),
            theme::card_bg(),
            4.5,
        ),
            (
            "error label",
            theme::error(),
            theme::card_bg(),
            4.5,
        ),
            (
            "selected outline / canvas",
            theme::teal(),
            theme::canvas_bg(),
            3.0,
        ),
            (
            "selected outline / off card",
            theme::teal(),
            theme::card_off_bg(),
            3.0,
        ),
            (
                "egui selection stroke / fill",
                visuals.selection.stroke.color,
                visuals.selection.bg_fill,
                3.0,
            ),
        ],
        true,
    );
}

#[test]
fn legacy_dark_boundary_report() {
    let ctx = dark_context();
    audit(&boundary_pairs(&ctx.style().visuals), false);
    // These are advisory surface/state comparisons, not standalone WCAG gates.
    // In particular, selection has an existing 2pt vs 1pt canvas outline.
    for (label, a, b) in [
        ("normal card / canvas", theme::card_bg(), theme::canvas_bg()),
        ("off card / normal card", theme::card_off_bg(), theme::card_bg()),
        ("panel / workspace", theme::panel_bg(), theme::workspace_bg()),
        ("toolbar / workspace", theme::toolbar_bg(), theme::workspace_bg()),
        ("status / workspace", theme::status_bg(), theme::workspace_bg()),
        ("selected / ordinary outline", theme::teal(), theme::card_border()),
    ] {
        println!("{label}: {:.3}:1 (advisory)", contrast(a, b));
    }
}

// Main has known weak edges. Keep the baseline report runnable in the normal
// suite; the explicit acceptance command must fail until the edges are fixed.
// Re-run this test on the reconciled #1652 candidate before integrating it.
#[test]
#[ignore = "known legacy Dark boundary gaps; explicit integration acceptance gate"]
fn legacy_dark_boundary_acceptance() {
    let ctx = dark_context();
    audit(&boundary_pairs(&ctx.style().visuals), true);
}
