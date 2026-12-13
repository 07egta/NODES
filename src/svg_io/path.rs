//! SVG 2 path grammar. Keep absolute polynomial and conic commands rather than samples.

pub type Point = [f64; 2];
pub(crate) const MAX_COMMANDS: usize = 100_000;
pub(crate) const LIMIT: f64 = 1.0e12;
pub(crate) type Res<T> = Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Move(Point),
    Line(Point),
    Quadratic(Point, Point),
    Cubic(Point, Point, Point),
    Arc {
        radii: Point,
        rotation: f64,
        large: bool,
        sweep: bool,
        end: Point,
    },
    Close,
}

pub(crate) fn finite(x: f64) -> Res<f64> {
    if x.is_finite() && x.abs() <= LIMIT {
        Ok(x)
    } else {
        Err("SVG: non-finite or excessive coordinate".into())
    }
}

pub(crate) struct Scanner<'a> {
    pub(crate) input: &'a [u8],
    pub(crate) at: usize,
}

impl<'a> Scanner<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        Self {
            input: text.as_bytes(),
            at: 0,
        }
    }

    pub(crate) fn peek(&self) -> Option<u8> {
        self.input.get(self.at).copied()
    }

    pub(crate) fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.at += 1;
        }
    }

    fn separator(&mut self, comma: bool) {
        self.ws();
        if comma && self.peek() == Some(b',') {
            self.at += 1;
            self.ws();
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.at += 1;
        }
        self.at - start
    }

    pub(crate) fn number(&mut self, comma: bool) -> Res<f64> {
        self.separator(comma);
        let start = self.at;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.at += 1;
        }
        let mut count = self.digits();
        if self.peek() == Some(b'.') {
            self.at += 1;
            count += self.digits();
        }
        if count == 0 {
            return Err("SVG: expected a number".into());
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return Err("SVG: malformed exponent".into());
            }
        }
        let token = std::str::from_utf8(&self.input[start..self.at])
            .map_err(|_| "SVG: invalid numeric token")?;
        let value = finite(token.parse().map_err(|_| "SVG: invalid number")?)?;
        if value == 0.
            && token
                .split(['e', 'E'])
                .next()
                .is_some_and(|m| m.bytes().any(|c| matches!(c, b'1'..=b'9')))
        {
            return Err("SVG: number underflows to zero".into());
        }
        Ok(value)
    }

    fn flag(&mut self) -> Res<bool> {
        self.separator(true);
        let value = match self.peek() {
            Some(b'0') => false,
            Some(b'1') => true,
            _ => return Err("SVG: arc flag must be 0 or 1".into()),
        };
        self.at += 1;
        Ok(value)
    }

    fn point(&mut self, comma: bool, origin: Point) -> Res<Point> {
        Ok([
            finite(self.number(comma)? + origin[0])?,
            finite(self.number(true)? + origin[1])?,
        ])
    }
}

fn reflected(p: Point, control: Point) -> Res<Point> {
    Ok([
        finite(2.0 * p[0] - control[0])?,
        finite(2.0 * p[1] - control[1])?,
    ])
}

/// Expand relative, repeated, horizontal/vertical and smooth commands. The
/// close command stays distinct from a line, and every moveto stays distinct.
pub fn parse_path(text: &str, stop: &dyn Fn() -> bool) -> Res<Vec<Command>> {
    if text.len() > 8 * 1024 * 1024 {
        return Err("SVG: path byte limit".into());
    }
    let mut scan = Scanner::new(text);
    let mut commands = Vec::new();
    let mut current = [0.0; 2];
    let mut start = current;
    let mut previous = None;
    loop {
        scan.ws();
        let Some(next) = scan.peek() else {
            break;
        };
        if stop() || commands.len() >= MAX_COMMANDS {
            return Err("SVG: cancelled or path command limit".into());
        }
        let explicit = next.is_ascii_alphabetic();
        let letter = if explicit {
            scan.at += 1;
            next
        } else {
            previous.ok_or("SVG: missing path command")?
        };
        let code = letter.to_ascii_uppercase();
        if commands.is_empty() && code != b'M' {
            return Err("SVG: path must start with moveto".into());
        }
        let relative = letter.is_ascii_lowercase();
        let base = if relative { current } else { [0.0; 2] };
        let comma = !explicit;
        let command = match code {
            b'M' | b'L' => {
                let p = scan.point(comma, base)?;
                current = p;
                if code == b'M' {
                    start = p;
                    Command::Move(p)
                } else {
                    Command::Line(p)
                }
            }
            b'H' => {
                current[0] = finite(scan.number(comma)? + base[0])?;
                Command::Line(current)
            }
            b'V' => {
                current[1] = finite(scan.number(comma)? + base[1])?;
                Command::Line(current)
            }
            b'Q' | b'T' => {
                let control = if code == b'Q' {
                    scan.point(comma, base)?
                } else if let Some(Command::Quadratic(control, _)) = commands.last() {
                    reflected(current, *control)?
                } else {
                    current
                };
                current = scan.point(if code == b'Q' { true } else { comma }, base)?;
                Command::Quadratic(control, current)
            }
            b'C' | b'S' => {
                let c1 = if code == b'C' {
                    scan.point(comma, base)?
                } else if let Some(Command::Cubic(_, control, _)) = commands.last() {
                    reflected(current, *control)?
                } else {
                    current
                };
                let c2 = scan.point(if code == b'C' { true } else { comma }, base)?;
                current = scan.point(true, base)?;
                Command::Cubic(c1, c2, current)
            }
            b'A' => {
                let radii = [scan.number(comma)?.abs(), scan.number(true)?.abs()];
                let rotation = scan.number(true)?;
                let large = scan.flag()?;
                let sweep = scan.flag()?;
                current = scan.point(true, base)?;
                Command::Arc {
                    radii,
                    rotation,
                    large,
                    sweep,
                    end: current,
                }
            }
            b'Z' if explicit => {
                current = start;
                Command::Close
            }
            _ => return Err("SVG: unsupported or malformed path command".into()),
        };
        commands.push(command);
        previous = match letter {
            b'M' => Some(b'L'),
            b'm' => Some(b'l'),
            b'Z' | b'z' => None,
            _ => Some(letter),
        };
    }
    Ok(commands)
}

pub(crate) fn numbers(text: &str, max: usize) -> Res<Vec<f64>> {
    let mut scan = Scanner::new(text);
    let mut values = Vec::new();
    loop {
        scan.ws();
        if scan.peek().is_none() {
            return Ok(values);
        }
        if values.len() == max {
            return Err("SVG: too many numeric arguments".into());
        }
        values.push(scan.number(!values.is_empty())?);
    }
}

pub(crate) fn path_text(commands: &[Command]) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for command in commands {
        match *command {
            Command::Move([x, y]) => write!(out, "M{x:e} {y:e} "),
            Command::Line([x, y]) => write!(out, "L{x:e} {y:e} "),
            Command::Quadratic([a, b], [x, y]) => write!(out, "Q{a:e} {b:e} {x:e} {y:e} "),
            Command::Cubic([a, b], [c, d], [x, y]) => {
                write!(out, "C{a:e} {b:e} {c:e} {d:e} {x:e} {y:e} ")
            }
            Command::Arc {
                radii: [a, b],
                rotation,
                large,
                sweep,
                end: [x, y],
            } => write!(
                out,
                "A{a:e} {b:e} {rotation:e} {} {} {x:e} {y:e} ",
                u8::from(large),
                u8::from(sweep)
            ),
            Command::Close => write!(out, "Z "),
        }
        .expect("writing to String");
    }
    out.pop();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shorthand_and_compact_flags() {
        let p = parse_path(
            "m1,2 3,4h2v-1q2 3 4 5t4 5c1 2 3 4 5 6s7 8 9 10a3 4 0 015 6z",
            &|| false,
        )
        .unwrap();
        assert_eq!(p[1], Command::Line([4.0, 6.0]));
        assert_eq!(p[4], Command::Quadratic([8.0, 8.0], [10.0, 10.0]));
        assert_eq!(p[5], Command::Quadratic([12.0, 12.0], [14.0, 15.0]));
        assert_eq!(
            p[7],
            Command::Cubic([21.0, 23.0], [26.0, 29.0], [28.0, 31.0])
        );
        assert!(matches!(
            p[8],
            Command::Arc {
                large: false,
                sweep: true,
                ..
            }
        ));
        assert_eq!(parse_path(&path_text(&p), &|| false).unwrap(), p);
    }

    #[test]
    fn reject_incomplete_or_invalid_commands() {
        for bad in [
            "L1 2",
            "M1",
            "M,1 2",
            "M1,,2",
            "M1 2,",
            "M0 0 A1 1 0 2 1 3 4",
            "M1e 2",
            "M1e999 0",
            "M0 0 Z 1 2",
        ] {
            assert!(parse_path(bad, &|| false).is_err(), "{bad}");
        }
        assert!(parse_path("M0 0", &|| true).is_err());
    }
}
