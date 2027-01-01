//! Original SVG icons drawn as egui shapes, so they follow the theme and stay sharp at any scale.
//!
//! The files in `assets/icons` and `assets/logo` use a small subset of SVG: `path` (M L H V C Q Z,
//! upper case), `circle` and `rect`, with plain attributes. `currentColor` takes the colour given by
//! the caller. Filled shapes must be convex, except in `assets/logo`, which [`paint_logo`] draws as a
//! texture. The tests read every file and reject anything else.
use crate::theme;
use eframe::egui::{
    Color32, ColorImage, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, TextureOptions,
    epaint::PathShape,
};
use std::{collections::HashMap, sync::OnceLock};

/// The second colour of an icon; the light theme needs a darker tone of it.
const ACCENT: Color32 = Color32::from_rgb(255, 138, 101);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ink {
    Current,
    Fixed(Color32),
}

impl Ink {
    fn color(self, current: Color32) -> Color32 {
        match self {
            Ink::Current => current,
            Ink::Fixed(ACCENT) => theme::coral(),
            Ink::Fixed(color) => color,
        }
    }
}

#[derive(Clone, Debug)]
enum Form {
    Circle([f32; 2], f32),
    Path(Vec<[f32; 2]>, bool),
}

#[derive(Clone, Debug)]
struct Part {
    form: Form,
    fill: Option<(Ink, f32)>,
    stroke: Option<(Ink, f32)>,
}

/// One parsed icon in its own square units.
#[derive(Clone, Debug)]
pub struct Icon {
    size: f32,
    parts: Vec<Part>,
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = tag;
    while let Some(at) = rest.find(name) {
        let bounded = rest[..at].ends_with(char::is_whitespace);
        rest = &rest[at + name.len()..];
        if bounded && let Some(value) = rest.strip_prefix("=\"") {
            return value.split('"').next();
        }
    }
    None
}

fn number(tag: &str, name: &str) -> Option<f32> {
    attribute(tag, name)?.parse().ok()
}

fn ink(text: &str) -> Option<Ink> {
    if text == "currentColor" {
        return Some(Ink::Current);
    }
    let value = u32::from_str_radix(text.strip_prefix('#')?, 16).ok()?;
    let [_, r, g, b] = value.to_be_bytes();
    Some(Ink::Fixed(Color32::from_rgb(r, g, b)))
}

/// Flattens path data. Every returned contour has at least two points.
fn contours(data: &str) -> Option<Vec<(Vec<[f32; 2]>, bool)>> {
    let mut spaced = String::with_capacity(data.len() * 2);
    for ch in data.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' => {
                spaced.push(' ');
                spaced.push(ch);
                spaced.push(' ');
            }
            ',' => spaced.push(' '),
            '-' => spaced.push_str(" -"),
            _ => spaced.push(ch),
        }
    }
    let mut out: Vec<(Vec<[f32; 2]>, bool)> = Vec::new();
    let mut command = 'M';
    let mut tokens = spaced.split_ascii_whitespace().peekable();
    while let Some(&token) = tokens.peek() {
        if let Some(letter) = token.chars().next().filter(char::is_ascii_alphabetic) {
            tokens.next();
            command = letter;
            if letter == 'Z' {
                out.last_mut()?.1 = true;
                continue;
            }
        }
        let mut next = || tokens.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
        if command == 'M' {
            out.push((vec![[next()?, next()?]], false));
            command = 'L';
            continue;
        }
        let points = &mut out.last_mut()?.0;
        let from = *points.last()?;
        match command {
            'L' => points.push([next()?, next()?]),
            'H' => points.push([next()?, from[1]]),
            'V' => points.push([from[0], next()?]),
            'C' | 'Q' => {
                let a = [next()?, next()?];
                let b = [next()?, next()?];
                // A quadratic curve is the cubic with both handles at two thirds.
                let (a, b, to) = if command == 'C' {
                    (a, b, [next()?, next()?])
                } else {
                    let near =
                        |p: [f32; 2]| std::array::from_fn(|i| p[i] + (a[i] - p[i]) * 2. / 3.);
                    (near(from), near(b), b)
                };
                const STEPS: usize = 14;
                for step in 1..=STEPS {
                    let t = step as f32 / STEPS as f32;
                    let s = 1. - t;
                    points.push(std::array::from_fn(|i| {
                        s * s * s * from[i]
                            + 3. * s * s * t * a[i]
                            + 3. * s * t * t * b[i]
                            + t * t * t * to[i]
                    }));
                }
            }
            _ => return None,
        }
    }
    (!out.is_empty() && out.iter().all(|(points, _)| points.len() > 1)).then_some(out)
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<[f32; 2]> {
    if r <= 0. {
        return vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    }
    let mut points = Vec::new();
    for (cx, cy, quarter) in [
        (x + w - r, y + r, 3.),
        (x + w - r, y + h - r, 0.),
        (x + r, y + h - r, 1.),
        (x + r, y + r, 2.),
    ] {
        for step in 0..=6 {
            let angle = (quarter + step as f32 / 6.) * std::f32::consts::FRAC_PI_2;
            points.push([cx + r * angle.cos(), cy + r * angle.sin()]);
        }
    }
    points
}

/// Parses the shapes inside an `svg` or `symbol` element whose opening tag is `root`.
fn parse(root: &str, body: &str) -> Option<Icon> {
    let view: Vec<f32> = attribute(root, "viewBox")?
        .split_ascii_whitespace()
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let &[x, y, size, height] = view.as_slice() else {
        return None;
    };
    if x != 0. || y != 0. || size != height || size <= 0. {
        return None;
    }
    let mut parts = Vec::new();
    for tag in body.split('<').skip(1) {
        let tag = tag.split('>').next()?.trim_end_matches('/').trim_end();
        let name = tag.split_ascii_whitespace().next()?;
        let inherited = |key| attribute(tag, key).or_else(|| attribute(root, key));
        let paint = |key| match inherited(key) {
            None | Some("none") => Some(None),
            Some(text) => ink(text).map(Some),
        };
        let opacity = number(tag, "fill-opacity").unwrap_or(1.);
        let fill = paint("fill")?.map(|ink| (ink, opacity));
        let width = inherited("stroke-width").map_or(Some(1.), |text| text.parse().ok())?;
        let stroke = paint("stroke")?.map(|ink| (ink, width));
        let forms = match name {
            "path" => contours(attribute(tag, "d")?)?
                .into_iter()
                .map(|(points, closed)| Form::Path(points, closed))
                .collect(),
            "circle" => vec![Form::Circle(
                [number(tag, "cx")?, number(tag, "cy")?],
                number(tag, "r")?,
            )],
            "rect" => vec![Form::Path(
                rounded(
                    number(tag, "x")?,
                    number(tag, "y")?,
                    number(tag, "width")?,
                    number(tag, "height")?,
                    number(tag, "rx").unwrap_or(0.),
                ),
                true,
            )],
            _ => return None,
        };
        parts.extend(forms.into_iter().map(|form| Part { form, fill, stroke }));
    }
    (!parts.is_empty()).then_some(Icon { size, parts })
}

impl Icon {
    pub fn from_svg(text: &str) -> Option<Self> {
        let (root, body) = text.trim().strip_prefix("<svg")?.split_once('>')?;
        parse(root, body.strip_suffix("</svg>")?)
    }

    pub fn paint(&self, painter: &Painter, rect: Rect, color: Color32) {
        let scale = rect.width().min(rect.height()) / self.size;
        let origin = rect.center() - eframe::egui::Vec2::splat(self.size * scale * 0.5);
        let at = |p: [f32; 2]| -> Pos2 { origin + eframe::egui::vec2(p[0], p[1]) * scale };
        for part in &self.parts {
            let fill = part.fill.map_or(Color32::TRANSPARENT, |(ink, opacity)| {
                ink.color(color).gamma_multiply(opacity)
            });
            // Thin outlines would fade away on small cards.
            let stroke = part.stroke.map_or(Stroke::NONE, |(ink, width)| {
                Stroke::new((width * scale).max(1.), ink.color(color))
            });
            match &part.form {
                Form::Circle(center, radius) => {
                    painter.circle(at(*center), radius * scale, fill, stroke);
                }
                Form::Path(points, closed) => {
                    let screen: Vec<_> = points.iter().map(|p| at(*p)).collect();
                    // egui has butt caps; a dot at each end rounds them.
                    if !closed && stroke.width >= 1.5 {
                        for end in [screen[0], screen[screen.len() - 1]] {
                            painter.circle_filled(end, stroke.width * 0.5, stroke.color);
                        }
                    }
                    painter.add(Shape::Path(PathShape {
                        points: screen,
                        closed: *closed,
                        fill,
                        stroke: stroke.into(),
                    }));
                }
            }
        }
    }

    /// Straight RGBA pixels for the window icon, antialiased from exact distances.
    pub fn rasterize(&self, pixels: usize) -> Vec<u8> {
        let unit = self.size / pixels as f32;
        let mut rgba = vec![0u8; pixels * pixels * 4];
        for (i, out) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let p = [
                ((i % pixels) as f32 + 0.5) * unit,
                ((i / pixels) as f32 + 0.5) * unit,
            ];
            let mut pixel = [0f32; 4]; // premultiplied
            let mut over = |ink: Ink, coverage: f32| {
                // The window icon keeps the file's own colours in every theme.
                let color = match ink {
                    Ink::Current => Color32::WHITE,
                    Ink::Fixed(color) => color,
                };
                let alpha = coverage.clamp(0., 1.);
                for (value, channel) in pixel.iter_mut().zip([color.r(), color.g(), color.b(), 255])
                {
                    *value = f32::from(channel) * alpha + *value * (1. - alpha);
                }
            };
            for part in &self.parts {
                let (edge, inside) = match &part.form {
                    Form::Circle(c, r) => {
                        let d = (p[0] - c[0]).hypot(p[1] - c[1]) - r;
                        (d.abs(), d < 0.)
                    }
                    Form::Path(points, closed) => distance(points, *closed, p),
                };
                if let Some((ink, opacity)) = part.fill {
                    let signed = if inside { edge } else { -edge };
                    let coverage = (signed / unit + 0.5).clamp(0., 1.);
                    over(ink, coverage * opacity);
                }
                if let Some((ink, width)) = part.stroke {
                    over(ink, (width * 0.5 - edge) / unit + 0.5);
                }
            }
            let alpha = pixel[3].max(1e-3) / 255.;
            for (o, value) in out.iter_mut().zip(pixel) {
                *o = (value / alpha).round().clamp(0., 255.) as u8;
            }
            out[3] = pixel[3].round() as u8;
        }
        rgba
    }
}

/// Distance to the outline and whether the point is inside it (even-odd rule).
fn distance(points: &[[f32; 2]], closed: bool, p: [f32; 2]) -> (f32, bool) {
    let mut nearest = f32::MAX;
    let mut inside = false;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        if i + 1 == points.len() && !closed {
            break;
        }
        let (d, q) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
        let length = d[0] * d[0] + d[1] * d[1];
        let t = if length > 0. {
            ((q[0] * d[0] + q[1] * d[1]) / length).clamp(0., 1.)
        } else {
            0.
        };
        nearest = nearest.min((q[0] - d[0] * t).hypot(q[1] - d[1] * t));
    }
    (nearest, inside)
}

macro_rules! files {
    ($folder:literal: $($name:literal)+) => {
        &[$(($name, include_str!(concat!("../assets/", $folder, "/", $name, ".svg")))),+]
    };
}

const FILES: &[&[(&str, &str)]] = &[
    files!("icons/ui": "plus" "open" "save" "export" "library" "cube" "diag" "grid" "map" "fit"
        "maximize" "split" "inspector" "shading" "search" "options" "undo" "redo" "eye" "eye-off"
        "send" "receive"),
    files!("icons/category": "number" "curve" "surface" "solid" "transform" "array" "data"
        "physics" "mechanism" "gcode" "analysis" "generic"),
    files!("logo": "nodes-mark" "nodes-app-icon"),
];
/// One `symbol` per node kind, named like the kind.
const NODES: &str = include_str!("../assets/icons/nodes.svg");

/// An icon by file name. Unknown names give `None`.
pub fn named(name: &str) -> Option<&'static Icon> {
    static ICONS: OnceLock<HashMap<&'static str, Icon>> = OnceLock::new();
    ICONS
        .get_or_init(|| {
            FILES
                .iter()
                .copied()
                .flatten()
                .filter_map(|&(name, text)| Some((name, Icon::from_svg(text)?)))
                .collect()
        })
        .get(name)
}

/// The icon made for one node kind.
pub fn node(kind: nodes::model::NodeKind) -> Option<&'static Icon> {
    static ICONS: OnceLock<HashMap<String, Icon>> = OnceLock::new();
    ICONS
        .get_or_init(|| symbols(NODES).collect())
        .get(&format!("{kind:?}"))
}

fn symbols(text: &str) -> impl Iterator<Item = (String, Icon)> {
    text.split("<symbol").skip(1).filter_map(|symbol| {
        let (root, body) = symbol.split("</symbol>").next()?.split_once('>')?;
        Some((attribute(root, "id")?.to_owned(), parse(root, body)?))
    })
}

pub fn paint(painter: &Painter, rect: Rect, name: &str, color: Color32) {
    if let Some(icon) = named(name) {
        icon.paint(painter, rect, color);
    }
}

/// Draws a logo from `assets/logo` as an antialiased texture, because egui fills only convex paths.
/// `tint` colours the `currentColor` parts; pass white to keep the file's own colours.
pub fn paint_logo(painter: &Painter, rect: Rect, name: &str, tint: Color32) {
    let Some(icon) = named(name) else { return };
    let ctx = painter.ctx();
    let size = rect.width().min(rect.height());
    let pixels = (size * ctx.pixels_per_point()).ceil().clamp(1., 512.) as usize;
    let id = eframe::egui::Id::new(("logo", name));
    let cached = ctx.data(|data| data.get_temp::<(usize, TextureHandle)>(id));
    let texture = match cached {
        Some((made_for, texture)) if made_for == pixels => texture,
        _ => {
            let image = ColorImage::from_rgba_unmultiplied([pixels; 2], &icon.rasterize(pixels));
            let texture = ctx.load_texture(name, image, TextureOptions::LINEAR);
            ctx.data_mut(|data| data.insert_temp(id, (pixels, texture.clone())));
            texture
        }
    };
    painter.image(
        texture.id(),
        Rect::from_center_size(rect.center(), eframe::egui::Vec2::splat(size)),
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1., 1.)),
        tint,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, icon: &Icon) {
        for part in &icon.parts {
            assert!(
                part.fill.is_some() || part.stroke.is_some(),
                "{name}: a shape without fill and stroke is invisible"
            );
            let (points, radius) = match &part.form {
                Form::Circle(center, radius) => (vec![*center], *radius),
                Form::Path(points, closed) => {
                    assert!(
                        part.fill.is_none()
                            || *closed && (convex(points) || name.starts_with("nodes-")),
                        "{name}: filled shapes must be closed and convex"
                    );
                    (points.clone(), 0.)
                }
            };
            for v in points.into_iter().flatten() {
                assert!(
                    v - radius >= 0. && v + radius <= icon.size,
                    "{name}: {v} leaves the square"
                );
            }
        }
    }

    fn convex(points: &[[f32; 2]]) -> bool {
        let n = points.len();
        let turns: Vec<f32> = (0..n)
            .map(|i| {
                let [a, b, c] = [0, 1, 2].map(|k| points[(i + k) % n]);
                (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
            })
            .collect();
        turns.iter().all(|t| *t > -1e-2) || turns.iter().all(|t| *t < 1e-2)
    }

    #[test]
    fn every_svg_file_is_readable_and_stays_in_its_square() {
        for &(name, text) in FILES.iter().copied().flatten() {
            check(
                name,
                &Icon::from_svg(text).unwrap_or_else(|| panic!("{name}")),
            );
        }
    }

    #[test]
    fn every_node_symbol_is_readable_and_names_one_kind() {
        let mut seen = std::collections::BTreeSet::new();
        for (name, icon) in symbols(NODES) {
            check(&name, &icon);
            let mut key = String::new();
            for (i, ch) in name.char_indices() {
                if i > 0 && ch.is_ascii_uppercase() {
                    key.push('_');
                }
                key.push(ch.to_ascii_lowercase());
            }
            let kind = serde_json::from_value::<nodes::model::NodeKind>(key.into());
            assert!(
                kind.is_ok_and(|kind| format!("{kind:?}") == name),
                "{name} is not a node kind"
            );
            assert!(seen.insert(name), "duplicate symbol");
        }
        assert_eq!(seen.len(), NODES.matches("<symbol").count());
    }

    #[test]
    fn window_icon_is_opaque_inside_and_clear_outside() {
        let pixels = named("nodes-app-icon").unwrap().rasterize(64);
        assert_eq!(pixels[3], 0);
        assert_eq!(&pixels[(32 * 64 + 6) * 4..][..4], &[0, 0, 0, 255]);
        // The middle of the ribbon is white and the gap beside it shows the tile.
        assert_eq!(&pixels[(32 * 64 + 32) * 4..][..4], &[255; 4]);
        assert!(pixels[(36 * 64 + 25) * 4] < 90);
    }
}
