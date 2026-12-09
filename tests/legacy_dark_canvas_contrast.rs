//! Supplemental native-style audit for the legacy Dark theme.
//! #2024 owns the canvas semantic-pair/source-anchor fixture.
//! No production UI changes; this is not a pixel/GUI capture.

// Use the actual application palette without adding a module to src/theme.rs.
// Unused production helpers are expected in this independent test target.
#[allow(dead_code)]
#[path = "../src/theme.rs"]
mod theme;

use eframe::egui::{Color32, Context, Visuals};

struct Pair {
    label: &'static str,
    foreground: Color32,
    background: Color32,
    minimum: f64,
}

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
    for pair in pairs {
        let label = pair.label;
        let minimum = pair.minimum;
        let ratio = contrast(pair.foreground, pair.background);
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

// Additional pairs not covered by #2024's source-token canvas fixture:
// the minimap and live egui idle control boundary.
fn boundary_pairs(visuals: &Visuals) -> [Pair; 3] {
    [
        Pair {
            label: "minimap outline / panel",
            foreground: theme::card_border(),
            background: theme::panel_bg(),
            minimum: 3.0,
        },
        Pair {
            label: "idle control outline / weak fill",
            foreground: visuals.widgets.inactive.bg_stroke.color,
            background: visuals.widgets.inactive.weak_bg_fill,
            minimum: 3.0,
        },
        Pair {
            label: "idle control outline / panel fill",
            foreground: visuals.widgets.inactive.bg_stroke.color,
            background: visuals.panel_fill,
            minimum: 3.0,
        },
    ]
}

#[test]
fn legacy_dark_contrast_oracle_sanity() {
    assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 1e-12);
    assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 1e-12);
}

#[test]
fn legacy_dark_live_selection() {
    let ctx = dark_context();
    let style = ctx.style();
    let visuals = &style.visuals;
    audit(
        &[
            Pair {
                label: "egui selection stroke / fill",
                foreground: visuals.selection.stroke.color,
                background: visuals.selection.bg_fill,
                minimum: 3.0,
            },
        ],
        true,
    );
}

#[test]
fn legacy_dark_boundary_report() {
    let ctx = dark_context();
    audit(&boundary_pairs(&ctx.style().visuals), false);
    // Advisory: brightening ordinary outlines reduces their color-only
    // difference from selected outlines. The existing stroke widths differ.
    println!(
        "selected / ordinary outline: {:.3}:1 (advisory)",
        contrast(theme::teal(), theme::card_border())
    );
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
