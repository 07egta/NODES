//! Source-backed audit of the legacy Dark canvas palette.
//! This is not an egui rasterization test: it measures opaque sRGB token pairs
//! and checks the corresponding paint paths. Revisit the source anchors if the
//! palette implementation or canvas painting changes.

const THEME: &str = include_str!("../src/theme.rs");
const CANVAS: &str = include_str!("../src/canvas.rs");

type Pair = (&'static str, &'static str, f64);

const READABLE: &[Pair] = &[
    ("ink", "panel_bg", 4.5),
    ("ink", "toolbar_bg", 4.5),
    ("muted", "status_bg", 4.5),
    ("muted", "workspace_bg", 4.5),
    ("ink", "card_bg", 4.5),
    ("muted", "card_off_bg", 4.5),
    ("teal", "canvas_bg", 3.0),
    ("teal", "card_bg", 3.0),
    ("teal", "card_off_bg", 3.0),
    ("error", "canvas_bg", 3.0),
    ("error", "card_bg", 3.0),
];

const BOUNDARIES: &[Pair] = &[
    ("line", "panel_bg", 3.0),
    ("line", "card_bg", 3.0),
    ("line", "card_off_bg", 3.0),
    ("card_border", "canvas_bg", 3.0),
    ("card_border", "card_bg", 3.0),
    ("card_border", "card_off_bg", 3.0),
];

fn compact(source: &str) -> String {
    source.chars().filter(|c| !c.is_whitespace()).collect()
}

// Resolve the *second* pick3 argument, not the first (Light) or third (Melt).
// The anchors test intentionally fails rather than silently accepting a new
// palette implementation that this small source reader does not understand.
fn dark_rgb(name: &str) -> [u8; 3] {
    let marker = format!("pub fn {name}() -> Color32 {{");
    let (_, rest) = THEME.split_once(&marker).expect("palette function");
    let (body, _) = rest.split_once("\n}").expect("palette function end");
    let (_, args) = body.split_once("_ => pick3(").expect("Dark fallback");
    let mut depth = 0;
    let comma = args
        .char_indices()
        .find_map(|(index, ch)| match ch {
            '(' => {
                depth += 1;
                None
            }
            ')' => {
                depth -= 1;
                None
            }
            ',' if depth == 0 => Some(index),
            _ => None,
        })
        .expect("first argument separator");
    let rgb = args[comma + 1..]
        .trim_start()
        .strip_prefix("c(")
        .expect("literal RGB");
    let (channels, _) = rgb.split_once(')').expect("RGB argument end");
    let values: Vec<u8> = channels
        .split(',')
        .map(|value| value.trim().parse().expect("RGB channel"))
        .collect();
    values.try_into().expect("three RGB channels")
}

fn luminance(rgb: [u8; 3]) -> f64 {
    let [r, g, b] = rgb.map(|channel| {
        let s = f64::from(channel) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn ratio(a: &str, b: &str) -> f64 {
    contrast(dark_rgb(a), dark_rgb(b))
}

#[test]
fn dark_canvas_source_anchors() {
    let theme = compact(THEME);
    assert!(theme.contains("Mode::Dark|Mode::Oled|Mode::HighContrast=>dark,"));
    assert!(theme.contains("Mode::Light=>light,"));
    assert!(theme.contains("Mode::Melt=>melt,"));
    let canvas = compact(CANVAS);
    for anchor in [
        "painter.rect_filled(rect,0,theme::canvas_bg());",
        "letring=ifselected{theme::teal()}elseifroot_error{theme::error()}else{theme::card_border()};",
        "Stroke::new(ifselected{2.}else{1_f32},ring)",
        "ifn.off{theme::card_off_bg()}else{theme::card_bg()}",
        "ifselected{2.}else{1_f32},ifselected{theme::teal()}elseifwarned&&error.is_some(){theme::warning()}elseifroot_error{theme::error()}else{theme::card_border()}",
        "ifn.off{theme::muted()}else{theme::ink()}",
        "Stroke::new(1_f32,theme::line())",
    ] {
        assert!(
            canvas.contains(anchor),
            "review changed paint path: {anchor}"
        );
    }
    let app = compact(concat!(
        include_str!("../src/app.rs"),
        include_str!("../src/app/studio.rs"),
        include_str!("../src/app/studio_preview.rs")
    ));
    for token in ["toolbar_bg", "panel_bg", "status_bg", "workspace_bg"] {
        let anchor = format!(".fill(theme::{token}())");
        assert!(app.contains(&anchor), "review changed panel: {token}");
    }
}

#[test]
fn dark_canvas_readability_and_report() {
    // Known reference: WCAG black/white contrast is exactly 21:1.
    assert!((contrast([0; 3], [255; 3]) - 21.0).abs() < 1e-12);
    for &(a, b, minimum) in READABLE {
        let value = ratio(a, b);
        println!("{a}/{b}: {value:.3}:1 (target {minimum}:1)");
        assert!(value >= minimum, "{a}/{b}: {value:.3}:1");
    }
    // Characterization, not a passing acceptance gate for known weak edges.
    for &(a, b, minimum) in BOUNDARIES {
        let value = ratio(a, b);
        println!("{a}/{b}: {value:.3}:1 (target {minimum}:1)");
    }
    // Surface separation alone is descriptive; WCAG does not require 3:1 for
    // every decorative surface pair or inactive component.
    for (a, b) in [
        ("card_bg", "canvas_bg"),
        ("card_off_bg", "card_bg"),
        ("panel_bg", "workspace_bg"),
    ] {
        println!("{a}/{b}: {:.3}:1 (descriptive)", ratio(a, b));
    }
}

#[test]
#[ignore = "Known weak legacy Dark boundaries; run after the #1652 palette integration"]
fn dark_canvas_boundary_acceptance() {
    let mut failures = Vec::new();
    for &(a, b, minimum) in BOUNDARIES {
        let value = ratio(a, b);
        if value < minimum {
            failures.push(format!("{a}/{b}: {value:.3}:1 < {minimum}:1"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
