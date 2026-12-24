//! 輪郭を SolidCraft の `sketch.insert_svg` が読む SVG にする。
//! 1 単位 = 1 mm。SVG は y が下向きなので符号を反転する。

use crate::{
    fit::{Loop, Piece},
    shape::Pt,
};

const HEAD: &str =
    "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 100 100' width='100mm' height='100mm'>";

fn number(value: f64) -> String {
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

fn at(p: Pt) -> String {
    format!("{} {}", number(p[0]), number(-p[1]))
}

fn element(outline: &Loop) -> String {
    match outline {
        Loop::Circle { center, radius } => {
            let (x, y, r) = (number(center[0]), number(-center[1]), number(*radius));
            format!("<circle cx='{x}' cy='{y}' r='{r}'/>")
        }
        Loop::Path { start, pieces } => {
            let mut d = format!("M{}", at(*start));
            for (i, piece) in pieces.iter().enumerate() {
                match piece {
                    // 閉じる直線は Z が引く。
                    Piece::Line { .. } if i + 1 == pieces.len() => {}
                    Piece::Line { to } => d.push_str(&format!("L{}", at(*to))),
                    Piece::Arc {
                        to,
                        radius,
                        large,
                        ccw,
                    } => {
                        let (r, large) = (number(*radius), u8::from(*large));
                        // 上下を反転しても見た目の向きは同じ。SVG の 1 は時計回り。
                        let sweep = u8::from(!*ccw);
                        d.push_str(&format!("A{r} {r} 0 {large} {sweep} {}", at(*to)));
                    }
                }
            }
            format!("<path d='{d}Z'/>")
        }
    }
}

pub fn text(outlines: &[Loop]) -> String {
    let body: String = outlines.iter().map(element).collect();
    format!("{HEAD}{body}</svg>")
}

/// 中心が原点の長方形。
pub fn rectangle(width: f64, height: f64) -> Loop {
    let (x, y) = (width * 0.5, height * 0.5);
    let start = [-x, -y];
    Loop::Path {
        start,
        pieces: [[x, -y], [x, y], [-x, y], start]
            .map(|to| Piece::Line { to })
            .to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_y_up_outlines_as_y_down_svg() {
        let outlines = [
            rectangle(10., 4.),
            Loop::Circle {
                center: [1., 0.5],
                radius: 0.25,
            },
            Loop::Path {
                start: [1., 0.],
                pieces: vec![
                    Piece::Arc {
                        to: [-1., 0.],
                        radius: 1.,
                        large: false,
                        ccw: true,
                    },
                    Piece::Line { to: [1., 0.] },
                ],
            },
        ];
        assert_eq!(outlines.iter().map(Loop::edges).sum::<usize>(), 7);
        assert_eq!(
            text(&outlines),
            format!(
                "{HEAD}<path d='M-5 2L5 2L5 -2L-5 -2Z'/><circle cx='1' cy='-0.5' r='0.25'/>\
                 <path d='M1 0A1 1 0 0 0 -1 0Z'/></svg>"
            )
        );
    }
}
