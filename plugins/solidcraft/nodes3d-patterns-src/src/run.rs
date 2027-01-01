//! 画面の設定を読み、模様を計算して SolidCraft のコマンドで形にする。

use crate::{
    face,
    fit::{Loop, fit},
    graph,
    pattern::{self, DOT_GAP, Pattern, Role, Settings},
    region::{self, Cut, Face, Field},
    shape::{Polyline, Pt, bounds, center, distance, place},
    svg,
};
use serde_json::{Value, json};
use std::f64::consts::TAU;

/// 利用者が直せる間違い。`field` は画面の項目名。
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub field: &'static str,
    pub reason: String,
}

fn problem(field: &'static str, reason: impl Into<String>) -> Problem {
    Problem {
        field,
        reason: reason.into(),
    }
}

/// SolidCraft 側の窓口。試験では記録用の代役に置き換える。
pub trait Host: Sync {
    type Error: From<Problem>;
    fn run(&mut self, command: &str, params: Value) -> Result<Value, Self::Error>;
    fn progress(&mut self, fraction: f32, message: &str);
    fn warn(&mut self, message: &str);
    fn cancelled(&self) -> bool;
    /// 画面で選んだフォルダーの中のファイル。
    fn read(&mut self, folder: &str, path: &str) -> Result<Vec<u8>, Self::Error>;
}

/// 側面の数の上限。これを超えると SolidCraft の計算が何十秒もかかる。
const MOST_EDGES_NEW: usize = 6000;
const MOST_EDGES_JOIN: usize = 2400;
/// プレビューで立体まで作る上限。超えたら線だけを見せる。
const PREVIEW_EDGES_NEW: usize = 1500;
const PREVIEW_EDGES_JOIN: usize = 500;
/// プレビューで描く輪郭の数。1 つに 1 回コマンドを呼び、1 回の実行で呼べるのは 256 回まで。
const PREVIEW_LOOPS: usize = 235;

struct Params<'a>(&'a Value);

impl Params<'_> {
    fn number(&self, key: &'static str, default: f64, min: f64, max: f64) -> Result<f64, Problem> {
        let value = match &self.0[key] {
            Value::Null => default,
            v => v
                .as_f64()
                .ok_or_else(|| problem(key, "数値を入れてください。"))?,
        };
        if !(min..=max).contains(&value) {
            return Err(problem(
                key,
                format!("{min}〜{max} の範囲で入れてください。"),
            ));
        }
        Ok(value)
    }

    fn text(&self, key: &'static str, default: &'static str) -> Result<&str, Problem> {
        match &self.0[key] {
            Value::Null => Ok(default),
            v => v
                .as_str()
                .ok_or_else(|| problem(key, "文字で指定してください。")),
        }
    }

    fn choice<T: Copy>(
        &self,
        key: &'static str,
        choices: &[(&'static str, T)],
    ) -> Result<T, Problem> {
        let id = self.text(key, choices[0].0)?;
        choices
            .iter()
            .find(|c| c.0 == id)
            .map(|c| c.1)
            .ok_or_else(|| {
                let all: Vec<_> = choices.iter().map(|c| c.0).collect();
                problem(
                    key,
                    format!("「{id}」は選べません（{}）。", all.join(" / ")),
                )
            })
    }
}

#[derive(Clone, Debug)]
enum Place {
    Plate {
        round: bool,
        width: f64,
        height: f64,
        thickness: f64,
    },
    Face {
        body: String,
        index: u64,
        point: Value,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Finish {
    Through,
    Cut,
    Raise,
    Sketch,
}

/// 2 つの入口で共通の設定。
struct Job {
    place: Place,
    finish: Finish,
    depth: f64,
    margin: f64,
    whole: bool,
    invert: bool,
    angle: f64,
    web: f64,
}

impl Job {
    fn read(p: &Params) -> Result<Self, Problem> {
        let finish = p.choice(
            "operation",
            &[
                ("through", Finish::Through),
                ("cut", Finish::Cut),
                ("raise", Finish::Raise),
                ("sketch", Finish::Sketch),
            ],
        )?;
        let place = if p.choice("place", &[("plate", false), ("face", true)])? {
            let pick = &p.0["face"][0];
            let (Some(body), Some(index)) = (pick["body"].as_str(), pick["index"].as_u64()) else {
                return Err(problem(
                    "face",
                    "模様を付ける平らな面を 1 つ選んでください。",
                ));
            };
            Place::Face {
                body: body.into(),
                index,
                point: pick["point"].clone(),
            }
        } else {
            let round = p.choice("shape", &[("rectangle", false), ("circle", true)])?;
            let width = p.number("width", 120., 1., 2000.)?;
            Place::Plate {
                round,
                width,
                height: if round {
                    width
                } else {
                    p.number("height", 80., 1., 2000.)?
                },
                thickness: p.number("thickness", 3., 0.05, 500.)?,
            }
        };
        let depth = match finish {
            Finish::Cut | Finish::Raise => p.number("depth", 1., 0.01, 500.)?,
            _ => 0.,
        };
        if let (Place::Plate { thickness, .. }, Finish::Cut) = (&place, finish)
            && depth >= *thickness
        {
            let hint = format!(
                "板の厚み {thickness} mm より浅くしてください。抜くときは「貫通」を選びます。"
            );
            return Err(problem("depth", hint));
        }
        Ok(Self {
            place,
            finish,
            depth,
            margin: p.number("margin", 5., 0.5, 500.)?,
            whole: p.choice("edge", &[("clip", false), ("whole", true)])?,
            invert: p.choice("area", &[("cells", false), ("lines", true)])?,
            angle: p.number("angle", 0., -360., 360.)?,
            web: p.number("web", 1.5, 0.05, 100.)?,
        })
    }

    fn outline<H: Host>(&self, host: &mut H) -> Result<Face, H::Error> {
        match &self.place {
            Place::Plate {
                round: false,
                width,
                height,
                ..
            } => {
                let (x, y) = (width * 0.5, height * 0.5);
                Ok(Face {
                    outer: vec![[-x, -y], [x, -y], [x, y], [-x, y]],
                    holes: Vec::new(),
                })
            }
            Place::Plate { width, .. } => {
                let ring = (0..360).map(|k| TAU * k as f64 / 360.);
                let outer = ring
                    .map(|t| [width * 0.5 * t.cos(), width * 0.5 * t.sin()])
                    .collect();
                Ok(Face {
                    outer,
                    holes: Vec::new(),
                })
            }
            Place::Face { .. } => {
                // 輪郭を読むためだけの仮のスケッチ。読んだらすぐ取り消す。
                host.run(
                    "sketch.create",
                    json!({"plane": self.plane(), "project_edges": true}),
                )?;
                let sketch = host.run("sketch.inspect", json!({}))?;
                host.run("sketch.cancel", json!({}))?;
                Ok(face::outline(&sketch).map_err(|e| problem("face", e))?)
            }
        }
    }

    fn plane(&self) -> Value {
        match &self.place {
            Place::Plate { .. } => json!("XY"),
            Place::Face { body, index, point } => {
                json!({"face": point, "body": body, "index": index})
            }
        }
    }

    /// 模様を敷く範囲の幅と高さ。回すときはどの向きでも足りる正方形にする。
    fn cover(&self, field: &Field) -> [f64; 2] {
        let [lo, hi] = field.bounds();
        let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
        if self.angle % 180. == 0. {
            [w, h]
        } else {
            [w.hypot(h); 2]
        }
    }
}

/// 計算した線と、形にするときの決まり。
struct Art {
    title: String,
    lines: Vec<Polyline>,
    role: Role,
    enclosed: bool,
    nodes: usize,
    warnings: Vec<String>,
    /// 細かすぎるときに直してもらう項目と、今の値。
    size: Option<f64>,
}

/// 入口「pattern」: 同梱の模様から作る。
pub fn pattern<H: Host>(host: &mut H, params: &Value) -> Result<Value, H::Error> {
    let p = Params(params);
    let job = Job::read(&p)?;
    let kind = p.choice("pattern", &Pattern::ALL)?;
    let size = p.number("size", 12., 0.5, 1000.)?;
    let dot = p.number("dot", (size * 0.6).clamp(0.2, 1000.), 0.2, 1000.)?;
    let settings = Settings {
        pattern: kind,
        size,
        dot,
        dot_min: p.number("dot_min", (dot * 0.25).max(0.2), 0.2, 1000.)?,
        seed: p.number("seed", 1., 0., 65535.)?.round() as u32,
    };
    if kind.role() == Role::Lines && job.web >= size * 0.9 {
        return Err(problem(
            "web",
            "線が太すぎて、ますが残りません。大きさより細くしてください。",
        )
        .into());
    }
    let shape = job.outline(host)?;
    let field = Field::new(&shape, job.margin).ok_or_else(no_room)?;
    let [w, h] = job.cover(&field);
    host.progress(0.1, "模様を計算しています");
    let drawn = pattern::draw(&settings, w, h, &|| host.cancelled());
    let (mut drawing, middle) = drawn.map_err(|e| problem("size", e))?;
    place(
        &mut drawing.lines,
        middle,
        center(field.bounds()),
        1.,
        job.angle,
    );
    let mut warnings = Vec::new();
    if kind.role() == Role::Shapes {
        let dropped = region::drop_conflicts(&mut drawing.lines, DOT_GAP);
        // 中心のごく一部が重なるのは普通なので、多いときだけ知らせる。
        if dropped * 10 > drawing.lines.len() {
            warnings.push(format!(
                "重なる丸を {dropped} 個省きました。丸を小さくするか、大きさを広げてください。"
            ));
        }
    }
    let id = Pattern::ALL
        .iter()
        .find(|a| a.1 == kind)
        .map_or("", |a| a.0);
    let art = Art {
        title: id.into(),
        lines: drawing.lines,
        role: kind.role(),
        enclosed: false,
        nodes: drawing.nodes,
        warnings,
        size: Some(size),
    };
    build(host, &job, &shape, &field, art)
}

/// 入口「graph」: 利用者が NODES3D で作ったグラフから作る。
pub fn graph<H: Host>(host: &mut H, params: &Value) -> Result<Value, H::Error> {
    let p = Params(params);
    let job = Job::read(&p)?;
    let role = p.choice("role", &[("lines", Role::Lines), ("shapes", Role::Shapes)])?;
    let scale = p.number("scale", 1., 0.001, 1000.)?;
    let from_center = p.choice("align", &[("center", true), ("origin", false)])?;
    let (text, file) = (p.text("json", "")?, p.text("file", "")?.trim());
    let (source, title) = if !text.trim().is_empty() {
        (text.as_bytes().to_vec(), "graph".to_string())
    } else if file.is_empty() {
        return Err(problem(
            "file",
            "NODES3D の作品ファイル（例: 模様.morph）の名前を入れてください。",
        )
        .into());
    } else if p.text("folder", "")?.is_empty() {
        return Err(problem("folder", "作品ファイルがあるフォルダーを選んでください。").into());
    } else {
        let name = if file.contains('.') {
            file.to_string()
        } else {
            format!("{file}.morph")
        };
        (host.read("folder", &name)?, name)
    };
    let field_of_source = if text.trim().is_empty() {
        "file"
    } else {
        "json"
    };
    let graph = graph::read(&source).map_err(|e| problem(field_of_source, e))?;
    let shape = job.outline(host)?;
    let field = Field::new(&shape, job.margin).ok_or_else(no_room)?;
    host.progress(0.1, "ノードグラフを計算しています");
    let drawn = graph::evaluate(&graph, &|| host.cancelled());
    let mut drawing = drawn.map_err(|e| problem(field_of_source, e))?;
    let points = drawing.lines.iter().flat_map(|l| &l.points);
    let Some(range) = bounds(points) else {
        let why = "グラフの「出力」に曲線がありません。立体にする前の、平らな曲線を「出力」へつないでください。";
        return Err(problem(field_of_source, why).into());
    };
    let middle = if from_center { center(range) } else { [0., 0.] };
    place(
        &mut drawing.lines,
        middle,
        center(field.bounds()),
        scale,
        job.angle,
    );
    let mut warnings = Vec::new();
    if drawing.skipped > 0 {
        warnings.push(format!(
            "曲線ではない出力を {} 個使いませんでした。",
            drawing.skipped
        ));
    }
    if drawing.flattened {
        warnings.push("高さの違う曲線を、上から見た形に平らにしました。".into());
    }
    let art = Art {
        title,
        lines: drawing.lines,
        role,
        enclosed: true,
        nodes: drawing.nodes,
        warnings,
        size: None,
    };
    build(host, &job, &shape, &field, art)
}

fn no_room() -> Problem {
    problem("margin", "余白が大きすぎて、模様を置く場所が残りません。")
}

/// 抜いた部分の中に浮いて残る島を取り除く。戻り値は取り除いた数。
fn drop_islands(faces: &mut Vec<Face>) -> usize {
    let islands: Vec<Vec<Pt>> = faces
        .iter_mut()
        .flat_map(|f| std::mem::take(&mut f.holes))
        .collect();
    faces.retain(|f| !islands.iter().any(|island| inside(island, f.outer[0])));
    islands.len()
}

fn inside(ring: &[Pt], p: Pt) -> bool {
    let mut odd = false;
    for (i, a) in ring.iter().enumerate() {
        let b = ring[(i + 1) % ring.len()];
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            odd = !odd;
        }
    }
    odd
}

fn build<H: Host>(
    host: &mut H,
    job: &Job,
    shape: &Face,
    field: &Field,
    art: Art,
) -> Result<Value, H::Error> {
    host.progress(0.4, "抜く形を求めています");
    let cut = Cut {
        role: art.role,
        web: job.web,
        invert: job.invert,
        whole: job.whole,
        enclosed: art.enclosed,
        least: match (art.role, job.invert) {
            // 細い線を盛る・彫るときは、その線自体を捨てない。
            (Role::Lines, true) => (job.web * 0.25).min(0.2),
            (Role::Lines, false) => (job.web * 0.4).clamp(0.1, 0.5),
            (Role::Shapes, _) => 0.2,
        },
    };
    let size_field = if art.size.is_some() { "size" } else { "scale" };
    let mut faces = region::faces(&art.lines, field, &cut).map_err(|e| problem(size_field, e))?;
    let mut warnings = art.warnings;
    let mut islands = 0;
    if job.finish == Finish::Through {
        let floating = faces.iter().any(|f| !f.holes.is_empty());
        if job.invert && floating {
            let why = "線を貫通で抜くと、線に囲まれた部分が切り離されます。「抜く部分」を「ます」にするか、\
                       仕上げを「へこませる」か「盛り上げる」にしてください。";
            return Err(problem("area", why).into());
        }
        islands = drop_islands(&mut faces);
        if islands > 0 {
            warnings.push(format!(
                "どこにもつながらず浮いてしまう部分を {islands} 個取り除きました。"
            ));
        }
    }
    if faces.is_empty() {
        let why = if job.whole {
            "範囲に丸ごと入るますがありません。大きさを小さくするか、端を「切りそろえる」にしてください。"
        } else {
            "模様が残りませんでした。大きさを広げるか、線を細くしてください。"
        };
        return Err(problem(size_field, why).into());
    }
    let mut area = 0.;
    let mut loops: Vec<Loop> = Vec::with_capacity(faces.len());
    for face in &faces {
        let outer = fit(&face.outer);
        area += outer.area();
        loops.push(outer);
        for hole in &face.holes {
            let hole = fit(hole);
            area -= hole.area();
            loops.push(hole);
        }
    }
    let edges: usize = loops.iter().map(Loop::edges).sum();
    let fresh = matches!(
        (&job.place, job.finish),
        (Place::Plate { .. }, Finish::Through)
    );
    let most = if fresh {
        MOST_EDGES_NEW
    } else {
        MOST_EDGES_JOIN
    };
    if edges > most && job.finish != Finish::Sketch {
        let ratio = (edges as f64 / most as f64).sqrt() * 1.05;
        let hint = match art.size {
            Some(size) => format!(
                "大きさを {} mm 以上にしてください。",
                (size * ratio * 10.).ceil() / 10.
            ),
            None => "グラフのますを減らすか、倍率を大きくしてください。".into(),
        };
        return Err(problem(
            size_field,
            format!("模様が細かすぎます（辺が {edges} 本）。{hint}"),
        )
        .into());
    }
    let mut reply = json!({
        "pattern": art.title,
        "cells": faces.len(),
        "edges": edges,
        "area_mm2": round(area, 1e4),
        "area_ratio": round(area / Face::area(shape), 1e4),
        "field_mm2": round(field.area(), 1e4),
        "nodes": art.nodes,
    });
    let preview = host.run("plugin.preview", json!({}))?["preview"] == true;
    let limit = if fresh {
        PREVIEW_EDGES_NEW
    } else {
        PREVIEW_EDGES_JOIN
    };
    let coarse = || loops.iter().map(|l| l.coarse().len().max(1)).sum::<usize>();
    let heavy = preview && (loops.len() > PREVIEW_LOOPS || coarse() > limit);
    if heavy {
        reply["preview"] = json!("outline");
        nearest(&mut loops, center(field.bounds()), PREVIEW_LOOPS);
    }
    host.progress(0.6, "スケッチを描いています");
    let sketch_only = heavy || job.finish == Finish::Sketch;
    let made = Pen {
        host: &mut *host,
        preview,
    }
    .model(job, shape, loops, fresh, sketch_only)?;
    if let (Some(reply), Value::Object(made)) = (reply.as_object_mut(), made) {
        reply.extend(made);
    }
    if islands > 0 {
        reply["removed_islands"] = json!(islands);
    }
    if !warnings.is_empty() {
        for text in &warnings {
            host.warn(text);
        }
        reply["warnings"] = json!(warnings);
    }
    host.progress(1., "できました");
    Ok(reply)
}

fn round(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale
}

/// 中心に近い輪郭だけを残す。
fn nearest(loops: &mut Vec<Loop>, middle: Pt, count: usize) {
    let far = |l: &Loop| match l {
        Loop::Circle { center, .. } => distance(*center, middle),
        Loop::Path { start, .. } => distance(*start, middle),
    };
    loops.sort_by(|a, b| far(a).total_cmp(&far(b)));
    loops.truncate(count);
}

/// SolidCraft に形を描く。
struct Pen<'a, H> {
    host: &'a mut H,
    preview: bool,
}

impl<H: Host> Pen<'_, H> {
    fn model(
        mut self,
        job: &Job,
        shape: &Face,
        mut loops: Vec<Loop>,
        fresh: bool,
        sketch_only: bool,
    ) -> Result<Value, H::Error> {
        let (round, width, height, thickness) = match &job.place {
            Place::Plate {
                round,
                width,
                height,
                thickness,
            } => (*round, *width, *height, *thickness),
            Place::Face { body, .. } => {
                let sketch = self.draw(job.plane(), &loops)?;
                if sketch_only {
                    return Ok(json!({"sketch": sketch}));
                }
                self.host.progress(0.8, "面に模様を付けています");
                extrude(self.host, job, &sketch, body)?;
                return Ok(json!({"sketch": sketch, "body": body}));
            }
        };
        let outline = if round {
            fit(&shape.outer)
        } else {
            svg::rectangle(width, height)
        };
        let base = if sketch_only || fresh {
            // 外形と模様を 1 枚のスケッチにまとめ、穴のあいた板を 1 回の押し出しで作る。
            loops.insert(0, outline);
            self.draw(job.plane(), &loops)?
        } else {
            self.draw(job.plane(), &[outline])?
        };
        if sketch_only {
            return Ok(json!({"sketch": base}));
        }
        self.host.progress(0.7, "板を押し出しています");
        let plate = json!({"sketch": base, "distance": thickness, "operation": "new"});
        let body = self.host.run("solid.extrude", plate)?["created_bodies"][0].clone();
        if fresh {
            return Ok(json!({"sketch": base, "body": body}));
        }
        let list = self.host.run("model.faces", json!({"body": body}))?;
        let mut faces = list["faces"].as_array().into_iter().flatten();
        let top = faces.find(|f| f["plane_normal"][2].as_f64().is_some_and(|z| z > 0.999));
        let top =
            top.ok_or_else(|| problem("thickness", "作った板の上の面が見つかりませんでした。"))?;
        let plane = json!({"face": top["centroid"], "body": body, "index": top["index"]});
        let sketch = self.draw(plane, &loops)?;
        self.host.progress(0.8, "板に模様を付けています");
        extrude(self.host, job, &sketch, body.as_str().unwrap_or_default())?;
        Ok(json!({"sketch": sketch, "body": body}))
    }

    /// 新しいスケッチに輪郭を描いて閉じる。戻り値はスケッチの番号。
    fn draw(&mut self, plane: Value, loops: &[Loop]) -> Result<Value, H::Error> {
        let made = self.host.run("sketch.create", json!({"plane": plane}))?;
        if self.preview {
            // プレビューには SVG を入れる権限が渡らないので、1 つずつ粗く描く。
            for outline in loops {
                let (command, params) = match outline {
                    Loop::Circle { center, radius } => (
                        "sketch.circle.center",
                        json!({"center": center, "radius": radius, "connect": false}),
                    ),
                    path => (
                        "sketch.line",
                        json!({"points": path.coarse(), "closed": true, "infer": false, "connect": false}),
                    ),
                };
                self.host.run(command, params)?;
            }
        } else {
            let params = json!({"text": svg::text(loops), "at": [0, 0], "fixed": true});
            self.host.run("sketch.insert_svg", params)?;
        }
        self.host.run("sketch.finish", json!({}))?;
        Ok(made["sketch"].clone())
    }
}

fn extrude<H: Host>(host: &mut H, job: &Job, sketch: &Value, body: &str) -> Result<(), H::Error> {
    let mut params = match job.finish {
        Finish::Through => {
            json!({"through_all": true, "direction": "negative", "operation": "cut"})
        }
        Finish::Cut => json!({"distance": job.depth, "direction": "negative", "operation": "cut"}),
        Finish::Raise | Finish::Sketch => {
            json!({"distance": job.depth, "direction": "positive", "operation": "join"})
        }
    };
    params["sketch"] = sketch.clone();
    params["targets"] = json!([body]);
    host.run("solid.extrude", params).map(drop)
}
