//! Bounded recovery for raw print-control bytes inside a Part 21 numeric token.
//! The caller tries the unmodified input first and retains its diagnostic on failure.
const MAX_RETRY_BYTES: usize = 16 << 20;
const POLL: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Plain,
    String,
    Binary,
    Comment,
}

fn print_control(b: u8) -> bool {
    matches!(b, b'\r' | b'\n' | b'\t' | 0x0c)
}

fn number_start(b: u8) -> bool {
    b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')
}

fn number_char(b: u8) -> bool {
    number_start(b) || matches!(b, b'E' | b'e')
}

// This is not a numeric parser. It only identifies a possible wrapped numeric
// parameter; the unchanged parser must still accept the entire exchange.
pub(super) fn unwrap_numeric_controls(text: &str, cancelled: &dyn Fn() -> bool) -> Option<String> {
    if text.len() > MAX_RETRY_BYTES {
        return None;
    }
    let data = text.as_bytes();
    let mut state = State::Plain;
    let mut expect_param = false;
    let mut in_numeric = false;
    let mut out: Option<Vec<u8>> = None;
    let mut copied = 0;
    let mut i = 0;
    let mut poll_at = 0;
    while i < data.len() {
        if i >= poll_at {
            if cancelled() {
                return None;
            }
            poll_at = i + POLL;
        }
        let b = data[i];
        let peek = data.get(i + 1).copied();
        match state {
            State::String => {
                if b == b'\'' {
                    if peek == Some(b'\'') {
                        i += 1;
                    } else {
                        state = State::Plain;
                    }
                }
            }
            State::Binary => {
                if b == b'"' {
                    state = State::Plain;
                }
            }
            State::Comment => {
                if b == b'*' && peek == Some(b'/') {
                    state = State::Plain;
                    i += 1;
                }
            }
            State::Plain => {
                if print_control(b) {
                    if in_numeric {
                        let start = i;
                        i += 1;
                        while data.get(i).is_some_and(|b| print_control(*b)) {
                            if i >= poll_at {
                                if cancelled() {
                                    return None;
                                }
                                poll_at = i + POLL;
                            }
                            i += 1;
                        }
                        if data.get(i).is_some_and(|b| number_char(*b)) {
                            let output = out.get_or_insert_with(|| Vec::with_capacity(data.len()));
                            output.extend_from_slice(&data[copied..start]);
                            copied = i;
                        }
                        continue;
                    }
                } else if b == b'/' && peek == Some(b'*') {
                    state = State::Comment;
                    in_numeric = false;
                    i += 1;
                } else if matches!(b, b'\'' | b'"') {
                    state = if b == b'\'' { State::String } else { State::Binary };
                    expect_param = false;
                    in_numeric = false;
                } else if matches!(b, b'(' | b',') {
                    expect_param = true;
                    in_numeric = false;
                } else if in_numeric && number_char(b) {
                    // Leave numeric validation to the ordinary parser.
                } else if expect_param && number_start(b) {
                    in_numeric = true;
                    expect_param = false;
                } else {
                    expect_param = expect_param && b == b' ';
                    in_numeric = false;
                }
            }
        }
        i += 1;
    }
    let mut output = out?;
    output.extend_from_slice(&data[copied..]);
    String::from_utf8(output).ok()
}

pub(super) fn parse(
    text: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<super::p21::Exchange, String> {
    match super::p21::parse(text) {
        Ok(exchange) => Ok(exchange),
        Err(original) => {
            let Some(retry) = unwrap_numeric_controls(text, cancelled) else {
                return Err(original);
            };
            if cancelled() {
                return Err(original);
            }
            // On a failed repair keep the original byte offsets in the diagnostic.
            super::p21::parse(&retry).map_err(|_| original)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwrap_preserves_separators_metadata_and_utf8() {
        let before = "#1=A('日本3.\r\n00',\"123\n456\",/* 3.\t00 */3.\r\n00E+0, 4. 00);";
        let after = "#1=A('日本3.\r\n00',\"123\n456\",/* 3.\t00 */3.00E+0, 4. 00);";
        assert_eq!(unwrap_numeric_controls(before, &|| false).as_deref(), Some(after));
        assert!(unwrap_numeric_controls("#1=A(3. 00E+0);", &|| false).is_none());
        assert!(unwrap_numeric_controls(before, &|| true).is_none());
    }
}
