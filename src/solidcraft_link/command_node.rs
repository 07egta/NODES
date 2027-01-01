//! The SolidCraft コマンド node: modelling commands from its text run on the B-reps it receives,
//! in a SolidCraft session of its own that never sees the user's open design.

use super::session::{Scratch, Session};
use super::{Installation, Stop, candidates, find, string_list, utf8};
use crate::data_tree::match_branches;
use crate::kernel_bridge::{self as kb, BrepValue};
use crate::model::{Tree, Value};
use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const MAX_LINES: usize = 200;
/// Script lines times branches and numbers in one evaluation.
const MAX_COMMANDS: usize = 2_000;
pub(super) const OUT_OF_TIME: &str = "SolidCraft の計算が長すぎます";
const TIME_LIMIT: Duration = Duration::from_secs(300);
const MAX_STEP_BYTES: u64 = 256 * 1024 * 1024;

pub const DEFAULT_COMMANDS: &str =
    "# すべての辺を半径 $a で丸める\nsolid.fillet {\"edges\": $edges0, \"radius\": $a}";

/// Families whose commands build shapes. Reading, file, plugin, setting and window commands are
/// out of reach, so opening someone else's project cannot use SolidCraft to touch anything else.
const FAMILIES: &[&str] = &[
    "solid",
    "surface",
    "sketch",
    "construct",
    "plastic",
    "sheet",
    "body",
    "face",
    "form",
    "gear",
    "gears",
    "pulley",
    "shaft_spline",
    "frame",
    "weld",
    "parameters",
    "timeline",
];
const REFUSED_WORDS: &[&str] = &[
    "import",
    "export",
    "save",
    "file",
    "files",
    "link",
    "links",
    "script",
    "picture",
    "image",
    "canvas",
    "references",
];

fn permitted(id: &str) -> bool {
    let Some((family, rest)) = id.split_once('.') else {
        return false;
    };
    FAMILIES.contains(&family)
        && !rest.is_empty()
        && !(family == "sketch" && rest.starts_with("insert_"))
        && rest
            .split(['.', '_'])
            .all(|word| !REFUSED_WORDS.contains(&word))
}

/// True for a parameter that could name a file or address. A curve id in `path` and an
/// installed font's name are fine: they hold no separator, drive or extension.
fn names_a_file(params: &Json) -> bool {
    match params {
        Json::Object(map) => map.iter().any(|(key, value)| {
            let suspicious = match value {
                Json::String(text) => {
                    ["path", "file", "filename", "url", "font", "reference"]
                        .iter()
                        .any(|name| key == name || key.ends_with(&format!("_{name}")))
                        && text.contains(['.', '/', '\\', ':'])
                }
                value => key == "files" && *value != json!(false),
            };
            suspicious || names_a_file(value)
        }),
        Json::Array(list) => list.iter().any(names_a_file),
        _ => false,
    }
}

struct Line<'a> {
    number: usize,
    /// A leading `?` accepts SolidCraft's warnings for the line.
    lenient: bool,
    id: &'a str,
    params: &'a str,
}

fn parse(script: &str) -> Result<Vec<Line<'_>>, String> {
    let lines: Vec<_> = script
        .lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line.trim()))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(number, line)| {
            let (lenient, line) = match line.strip_prefix('?') {
                Some(line) => (true, line.trim_start()),
                None => (false, line),
            };
            let end = line
                .find(|c: char| c.is_whitespace() || c == '{')
                .unwrap_or(line.len());
            Line {
                number,
                lenient,
                id: &line[..end],
                params: line[end..].trim(),
            }
        })
        .collect();
    if lines.is_empty() {
        return Err("SolidCraft のコマンドを 1 行に 1 つ書いてください。".into());
    }
    if lines.len() > MAX_LINES {
        return Err(format!("コマンドは {MAX_LINES} 行までです。"));
    }
    if let Some(line) = lines.iter().find(|line| !permitted(line.id)) {
        return Err(format!(
            "{} 行目: 「{}」はこのノードでは使えません（形を作るコマンドだけ使えます）。",
            line.number, line.id
        ));
    }
    Ok(lines)
}

/// Replaces `$name` references with JSON (`$$` is a dollar sign). `lookup` returns None for an unknown name.
fn substitute(
    text: &str,
    lookup: &mut dyn FnMut(&str) -> Result<Option<Json>, String>,
) -> Result<String, String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('$') {
        if rest[at + 1..].starts_with('$') {
            out.push_str(&rest[..=at]);
            rest = &rest[at + 2..];
            continue;
        }
        let end = rest[at + 1..]
            .find(|c: char| !c.is_ascii_alphanumeric())
            .map_or(rest.len(), |end| at + 1 + end);
        let name = &rest[at + 1..end];
        let value = lookup(name)?.ok_or_else(|| {
            format!("「${name}」に入る値がありません。入力の接続を確認してください。")
        })?;
        // `"$0"` and `$0` both mean the name of body 0. A number inside quotes stays there,
        // because SolidCraft reads such text as an expression (`"$a / 2"`).
        let quoted = rest[..at].ends_with('"') && rest[end..].starts_with('"');
        if quoted && !value.is_number() {
            out.push_str(&rest[..at - 1]);
            out.push_str(&value.to_string());
            rest = &rest[end + 1..];
        } else {
            out.push_str(&rest[..at]);
            let json = value.to_string();
            // Within a longer text (`"part-$0"`) a name goes in without its own quotes.
            if value.is_string() && inside_text(&out) {
                out.push_str(&json[1..json.len() - 1]);
            } else {
                out.push_str(&json);
            }
            rest = &rest[end..];
        }
    }
    out.push_str(rest);
    Ok(out)
}

/// Whether the end of this unfinished JSON lies between two quotes.
fn inside_text(json: &str) -> bool {
    let mut inside = false;
    let mut escaped = false;
    for c in json.chars() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => inside = !inside,
            _ => {}
        }
    }
    inside
}

/// The installation used by nodes, looked up again only when the installed programs change.
fn installed(stop: Stop) -> Result<Installation, String> {
    static FOUND: Mutex<Option<(Vec<PathBuf>, Installation)>> = Mutex::new(None);
    let present = candidates();
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((seen, installation)) = &*found
        && *seen == present
        && installation.cli.is_file()
    {
        return Ok(installation.clone());
    }
    let installation = find(stop)?;
    *found = Some((present, installation.clone()));
    Ok(installation)
}

/// Runs the script for every branch, and within a branch once per number when `$a` to `$d`
/// (`inputs[1..]`) hold lists. Shorter branches and lists repeat their last entry, as in the
/// other nodes. `connected` is false when no B-rep input is wired: the script then starts from an
/// empty design, while a wired but empty branch gives an empty result.
///
/// `$0`, `$1`... name the branch's bodies, `$all` lists them, `$edges0`, `$faces0` and `$top0`
/// pick every edge, every face and the highest flat face of body 0, and `$last` is the body the
/// previous line made or changed.
pub fn run_commands(
    script: &str,
    connected: bool,
    inputs: &[Tree],
    stop: Stop,
) -> Result<Tree, String> {
    run_with(&installed, script, connected, inputs, stop)
}

pub(super) fn run_with(
    installation: &dyn Fn(Stop) -> Result<Installation, String>,
    script: &str,
    connected: bool,
    inputs: &[Tree],
    stop: Stop,
) -> Result<Tree, String> {
    let started = Instant::now();
    let late = || started.elapsed() > TIME_LIMIT;
    let result = run_until(installation, script, connected, inputs, &|| {
        stop() || late()
    });
    if late() && result.is_err() {
        return Err(format!(
            "{OUT_OF_TIME}（{} 秒を超えたので中断しました）。入力かコマンドを減らしてください。",
            TIME_LIMIT.as_secs()
        ));
    }
    result
}

fn run_until(
    installation: &dyn Fn(Stop) -> Result<Installation, String>,
    script: &str,
    connected: bool,
    inputs: &[Tree],
    stop: Stop,
) -> Result<Tree, String> {
    let lines = parse(script)?;
    let matched = match_branches(if connected {
        inputs
    } else {
        inputs.get(1..).unwrap_or(&[])
    })?;
    // One job per branch and number: the bodies and the values of $a to $d.
    let mut jobs = Vec::new();
    for branch in &matched {
        let (bodies, numbers): (&[Value], &[&[Value]]) = match branch.lists.split_first() {
            Some((bodies, numbers)) if connected => (bodies, numbers),
            _ => (&[], &branch.lists),
        };
        if (connected && bodies.is_empty()) || numbers.iter().any(|list| list.is_empty()) {
            continue;
        }
        let runs = numbers.iter().map(|list| list.len()).max().unwrap_or(1);
        for run in 0..runs {
            let values = numbers
                .iter()
                .map(|list| list[run.min(list.len() - 1)].number())
                .collect::<Result<Vec<_>, _>>()?;
            jobs.push((&branch.path, bodies, values));
        }
        if jobs.len().saturating_mul(lines.len()) > MAX_COMMANDS {
            return Err(format!(
                "SolidCraft で実行するコマンドが多すぎます（上限 {MAX_COMMANDS} 回）。枝か数値を減らしてください。"
            ));
        }
    }
    let mut result: BTreeMap<_, Vec<Value>> = matched
        .iter()
        .map(|branch| (branch.path.clone(), Vec::new()))
        .collect();
    if jobs.is_empty() {
        return Ok(Tree { branches: result });
    }
    let scratch = Scratch::new()?;
    let mut session = Session::start(
        &installation(stop)?.cli,
        &["--headless", "--allow-path", utf8(scratch.path())?],
        stop,
    )?;
    for (path, bodies, numbers) in jobs {
        let bodies = bodies
            .iter()
            .map(|value| match value {
                Value::Brep(brep) => Ok(brep.as_ref()),
                _ => Err("B-rep を接続してください。".to_owned()),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let made = run_once(
            &mut session,
            scratch.path(),
            &lines,
            &bodies,
            &numbers,
            stop,
        )?;
        result.entry(path.clone()).or_default().extend(made);
    }
    session.close();
    Ok(Tree { branches: result })
}

fn run_once(
    session: &mut Session,
    folder: &Path,
    lines: &[Line],
    bodies: &[&BrepValue],
    numbers: &[f64],
    stop: Stop,
) -> Result<Vec<Value>, String> {
    session.tool("new_design", json!({}), stop)?;
    let mut names: Vec<String> = Vec::new();
    if !bodies.is_empty() {
        let input = folder.join("input.step");
        std::fs::write(&input, kb::step_export(bodies, stop)?).map_err(|e| e.to_string())?;
        let reply = session.command(
            "file.insert_step",
            json!({"path": utf8(&input)?, "name": "NODES", "link": false, "flatten": true}),
            stop,
        )?;
        names = string_list(&reply["created_bodies"]);
        if names.len() != bodies.len() {
            return Err(format!(
                "SolidCraft が読んだ立体の数が違います（送信 {}、受信 {}）。",
                bodies.len(),
                names.len()
            ));
        }
    }
    execute_lines(lines, &names, numbers, |id, args| {
        session.command(id, args, stop)
    })?;
    // An open sketch hides everything built after it. Nothing to finish is the normal case.
    if let Err(error) = session.command("sketch.finish", json!({}), stop)
        && !error.contains("no sketch is being edited")
    {
        return Err(error);
    }
    let output = folder.join("output.step");
    let _ = std::fs::remove_file(&output);
    session.command("file.export_step", json!({"path": utf8(&output)?}), stop)?;
    let size = std::fs::metadata(&output).map_err(|e| e.to_string())?.len();
    if size > MAX_STEP_BYTES {
        return Err("SolidCraft の結果が大きすぎます。".into());
    }
    let text = std::fs::read_to_string(&output).map_err(|e| e.to_string())?;
    Ok(kb::step_import(&text, stop)?
        .into_iter()
        .map(|body| Value::Brep(Arc::new(body)))
        .collect())
}

/// Expand a command node against host-owned inputs. The caller must constrain
/// modelling commands and body references to the current transaction.
pub fn execute_script(
    script: &str,
    names: &[String],
    numbers: &[f64],
    command: impl FnMut(&str, Json) -> Result<Json, String>,
) -> Result<(), String> {
    execute_lines(&parse(script)?, names, numbers, command)
}

fn execute_lines(
    lines: &[Line],
    names: &[String],
    numbers: &[f64],
    mut command: impl FnMut(&str, Json) -> Result<Json, String>,
) -> Result<(), String> {
    let mut last: Option<String> = None;
    for line in lines {
        let at_line = |message: String| format!("{} 行目（{}）: {message}", line.number, line.id);
        let text = substitute(line.params, &mut |name| {
            let body = |digits: &str| digits.parse::<usize>().ok().and_then(|i| names.get(i));
            if let Some(index) = ["a", "b", "c", "d"]
                .iter()
                .position(|letter| *letter == name)
            {
                return Ok(numbers.get(index).map(|value| number(*value)));
            }
            for (prefix, pick) in [
                ("edges", Pick::Edges),
                ("faces", Pick::Faces),
                ("top", Pick::Top),
            ] {
                if let Some(body) = name.strip_prefix(prefix).and_then(body) {
                    return picks(&mut command, body, pick).map(Some);
                }
            }
            Ok(match name {
                "all" => Some(json!(names)),
                "last" => last.clone().map(Json::from),
                _ => body(name).cloned().map(Json::from),
            })
        })
        .map_err(at_line)?;
        let params: Json = if text.is_empty() {
            json!({})
        } else {
            serde_json::from_str(&text)
                .map_err(|e| at_line(format!("JSON の書き方を確認してください（{e}）。")))?
        };
        if !params.is_object() {
            return Err(at_line("パラメーターは { } で囲んでください。".into()));
        }
        if names_a_file(&params) {
            return Err(at_line("ファイルや URL は指定できません。".into()));
        }
        let reply = command(line.id, params).map_err(at_line)?;
        // A cut that removes nothing "succeeds" with a warning; do not hide that.
        if !line.lenient
            && let Some(warning) = warning(&reply)
        {
            return Err(at_line(format!(
                "SolidCraft の警告: {warning}（問題なければ行の先頭に ? を付けます）"
            )));
        }
        let created = string_list(&reply["created_bodies"]);
        let changed = string_list(&reply["changed_bodies"]);
        let removed = !string_list(&reply["removed_bodies"]).is_empty();
        last = match (created.as_slice(), changed.as_slice()) {
            ([only], _) | ([], [only]) => Some(only.clone()),
            ([], []) if !removed => last,
            // More than one: `$last` would be a guess.
            _ => None,
        };
    }
    Ok(())
}

/// Counts must arrive as whole numbers: SolidCraft refuses `3.0` for them.
fn number(value: f64) -> Json {
    if value.fract() == 0. && value.abs() < 1e15 {
        json!(value as i64)
    } else {
        json!(value)
    }
}

fn warning(reply: &Json) -> Option<String> {
    let text = match &reply["warning"] {
        Json::String(text) => text.clone(),
        _ => string_list(&reply["warnings"]).join(" / "),
    };
    (!text.is_empty()).then(|| text.chars().take(300).collect())
}

#[derive(Clone, Copy)]
enum Pick {
    Edges,
    Faces,
    Top,
}

/// SolidCraft has no "every edge" option, so edges and faces are listed first.
fn picks(
    run: &mut dyn FnMut(&str, Json) -> Result<Json, String>,
    body: &str,
    pick: Pick,
) -> Result<Json, String> {
    let (command, key) = match pick {
        Pick::Edges => ("model.edges", "edges"),
        Pick::Faces | Pick::Top => ("model.faces", "faces"),
    };
    let reply = run(command, json!({"body": body}))?;
    let list = reply[key]
        .as_array()
        .ok_or("SolidCraft から面や辺の一覧を受け取れません。")?;
    match pick {
        Pick::Edges => {
            return Ok(list
                .iter()
                .map(|edge| json!({"body": body, "index": edge["index"]}))
                .collect());
        }
        // Commands take a face as a point on it, not by index.
        Pick::Faces => return Ok(list.iter().map(|face| face["point"].clone()).collect()),
        Pick::Top => {}
    }
    let height = |face: &&Json| {
        let up = face["plane_normal"][2].as_f64().is_some_and(|z| z > 0.999);
        up.then(|| face["centroid"][2].as_f64()).flatten()
    };
    let top = list
        .iter()
        .filter_map(|face| Some((height(&face)?, face)))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .ok_or("上を向いた平らな面がありません。")?;
    Ok(json!([top.1["point"]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_modelling_commands_are_permitted() {
        for id in [
            "solid.fillet",
            "surface.loft",
            "sketch.spline.insert_point",
            "gear.insert",
            "frame.profile.insert",
        ] {
            assert!(permitted(id), "{id}");
        }
        for id in [
            "file.export_step",
            "sheet.export_dxf",
            "sketch.import_dxf",
            "component.update_links",
            "sketch.insert_svg",
            "sketch.update_references",
            "inspect.compare_picture",
            "plugin.install",
            "script.run",
            "solid",
            "solid.",
            "",
        ] {
            assert!(!permitted(id), "{id}");
        }
        assert!(names_a_file(&json!({"a": [{"path": "C:/x"}]})));
        assert!(names_a_file(&json!({"font": "local.ttf"})));
        assert!(names_a_file(&json!({"files": true})));
        assert!(!names_a_file(
            &json!({"path": ["w1"], "body": "x.1", "profile": "a.b", "font": "Arial"})
        ));
        assert!(!names_a_file(&json!({"path": "l1"})));
    }

    #[test]
    fn references_become_json() {
        let mut lookup = |name: &str| {
            Ok(match name {
                "0" => Some(json!("Body \"1\"")),
                "a" => Some(json!(2.5)),
                "all" => Some(json!(["x", "y"])),
                _ => None,
            })
        };
        let text = r#"{"body":"$0","tools":$all,"r":$a,"h":"$a / 2","b":$0}"#;
        let made: Json = serde_json::from_str(&substitute(text, &mut lookup).unwrap()).unwrap();
        assert_eq!(
            made,
            json!({"body": "Body \"1\"", "tools": ["x", "y"], "r": 2.5, "h": "2.5 / 2",
                "b": "Body \"1\""})
        );
        assert_eq!(substitute("\"$$5\"", &mut lookup).unwrap(), "\"$5\"");
        let mut name = |_: &str| Ok(Some(Json::from("Body \"1")));
        let made = substitute(r#"{"name": "part-$0 a", "b": $0}"#, &mut name).unwrap();
        let made: Json = serde_json::from_str(&made).unwrap();
        assert_eq!(
            made,
            serde_json::json!({"name": "part-Body \"1 a", "b": "Body \"1"})
        );
        assert!(substitute("$9", &mut lookup).is_err());
    }

    #[test]
    fn script_errors_name_the_line() {
        let lines = parse("# note\n\nsolid.box{\"length\":1}\nsolid.shell {}").unwrap();
        assert_eq!(
            (lines[0].number, lines[0].id, lines[0].params),
            (3, "solid.box", "{\"length\":1}")
        );
        assert!(parse("? solid.cut {}").unwrap()[0].lenient);
        assert!(
            parse("solid.box {}\nfile.save {}")
                .err()
                .unwrap()
                .starts_with("2 行目")
        );
        assert!(parse("# only a note").is_err());
    }
}
