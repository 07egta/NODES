//! Source-token audit of the legacy Dark canvas and its adjacent controls.
//! No production UI or palette changes; this is not a pixel/GUI capture.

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
    for &Pair {
        label,
        foreground,
        background,
        minimum,
    } in pairs
    {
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
        Pair {
            label: "node outline / canvas",
            foreground: theme::card_border(),
            background: theme::canvas_bg(),
            minimum: 3.0,
        },
        Pair {
            label: "node outline / card",
            foreground: theme::card_border(),
            background: theme::card_bg(),
            minimum: 3.0,
        },
        Pair {
            label: "node outline / off card",
            foreground: theme::card_border(),
            background: theme::card_off_bg(),
            minimum: 3.0,
        },
        Pair {
            label: "minimap outline / panel",
            foreground: theme::card_border(),
            background: theme::panel_bg(),
            minimum: 3.0,
        },
        Pair {
            label: "separator token / panel",
            foreground: theme::line(),
            background: theme::panel_bg(),
            minimum: 3.0,
        },
        Pair {
            label: "separator token / workspace",
            foreground: theme::line(),
            background: theme::workspace_bg(),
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
fn legacy_dark_text_and_selection() {
    let ctx = dark_context();
    let style = ctx.style();
    let visuals = &style.visuals;
    audit(
        &[
            Pair {
                label: "canvas ink",
                foreground: theme::ink(),
                background: theme::canvas_bg(),
                minimum: 4.5,
            },
            Pair {
                label: "workspace ink",
                foreground: theme::ink(),
                background: theme::workspace_bg(),
                minimum: 4.5,
            },
            Pair {
                label: "toolbar ink",
                foreground: theme::ink(),
                background: theme::toolbar_bg(),
                minimum: 4.5,
            },
            Pair {
                label: "status muted",
                foreground: theme::muted(),
                background: theme::status_bg(),
                minimum: 4.5,
            },
            Pair {
                label: "off node label",
                foreground: theme::muted(),
                background: theme::card_off_bg(),
                minimum: 4.5,
            },
            Pair {
                label: "card muted",
                foreground: theme::muted(),
                background: theme::card_bg(),
                minimum: 4.5,
            },
            Pair {
                label: "linked label",
                foreground: theme::teal(),
                background: theme::card_bg(),
                minimum: 4.5,
            },
            Pair {
                label: "error label",
                foreground: theme::error(),
                background: theme::card_bg(),
                minimum: 4.5,
            },
            Pair {
                label: "selected outline / canvas",
                foreground: theme::teal(),
                background: theme::canvas_bg(),
                minimum: 3.0,
            },
            Pair {
                label: "selected outline / off card",
                foreground: theme::teal(),
                background: theme::card_off_bg(),
                minimum: 3.0,
            },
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
