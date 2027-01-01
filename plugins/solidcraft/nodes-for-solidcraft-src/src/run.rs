//! Materialise the evaluated graph into a single SolidCraft transaction.
//! Recorded command results are replayed only after checking all owned feature definitions.
use super::*;
use nodes::{
    engine::Evaluation,
    model::{Tree, Value},
    solidcraft_link::execute_script,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Serialize, Deserialize)]
struct Step {
    command: String,
    args: J,
    reply: J,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Link {
    features: BTreeMap<u64, String>,
    steps: Vec<Step>,
    paths: BTreeSet<String>,
}
impl Link {
    pub fn summary(&self) -> String {
        format!(
            "履歴 {} 件 · {}",
            self.features.len(),
            self.paths.iter().cloned().collect::<Vec<_>>().join(" / ")
        )
    }
}

const UNSAFE: &str = "グラフで作った形に手で加えた変更があるため、作り直せません。加えた履歴を元に戻すか、先に「ベイク」してください。";
fn doc(h: &mut impl Host) -> R<J> {
    let d = h.call("document.inspect", json!({}))?;
    let rows = d["timeline"].as_array().ok_or(UNSAFE)?;
    if !d["active_sketch"].is_null()
        || d["units"] != "mm"
        || d["marker"].as_u64() != Some(rows.len() as u64)
        || rows.iter().any(|r| !r["error"].is_null())
    {
        return Err("単位を mm にし、スケッチと履歴の編集・エラーを解消してください。".into());
    }
    Ok(d)
}
fn fingerprint(h: &mut impl Host, feature: u64) -> R<String> {
    let mut info = h
        .call("timeline.inspect", json!({"feature":feature}))
        .map_err(|_| UNSAFE)?;
    if info["id"] != feature
        || info["suppressed"] == true
        || info["rolled_back"] == true
        || !info["error"].is_null()
    {
        return Err(UNSAFE.into());
    }
    // SolidCraft names the bodies once the run is over, so their names are no sign of an edit.
    if let Some(definition) = info["definition"].as_object_mut() {
        definition.remove("body_names");
    }
    Ok(hash(info.to_string().as_bytes()))
}

/// SolidCraft publishes written files only after the entry has finished, so a shape that travels
/// through a file needs two calls: the first writes the file, the second inserts it.
pub const PREPARED: &str = "交換ファイルを用意しました。もう一度「実行」してください。";

/// Builds the graph and records what it made in `link`. `false`: exchange files were written and
/// nothing is built yet; run once more.
///
/// New values are put into the features the last run made. Where that can't be done, as after a
/// wiring change, those features are deleted and made anew, but only while they are all the
/// design has and nobody changed them: what the user added by hand is never lost.
pub fn build(h: &mut impl Host, graph: &Graph, link: &mut Option<Link>) -> R<bool> {
    let made = match update(h, graph, link.as_ref()) {
        Err(problem) if problem.contains(UNSAFE) && link.is_some() => {
            let owned = link.as_ref().map(|l| &l.features).ok_or(UNSAFE)?;
            let rows = doc(h)?["timeline"].as_array().map_or(0, Vec::len);
            // A failed update may have changed some of them, so `update` says who changed them.
            if problem.ends_with(EDITED) || rows != owned.len() {
                return Err(UNSAFE.into());
            }
            let features: Vec<_> = owned.keys().copied().collect();
            h.call("timeline.delete", json!({"features":features}))?;
            *link = None;
            update(h, graph, None)?
        }
        made => made?,
    };
    let built = made.is_some();
    if built {
        *link = made;
    }
    Ok(built)
}

/// Ends the problem when the user changed or deleted a feature the last run made.
const EDITED: &str = "（手で変更済み）";

fn update(h: &mut impl Host, graph: &Graph, old: Option<&Link>) -> R<Option<Link>> {
    let before = doc(h)?;
    let existing: BTreeSet<_> = before["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| id(r, "id"))
        .collect::<R<_>>()?;
    if let Some(link) = old {
        for (&feature, mark) in &link.features {
            if !existing.contains(&feature) || fingerprint(h, feature).as_ref() != Ok(mark) {
                return Err(format!("{UNSAFE}{EDITED}"));
            }
        }
    }
    let mut local = graph.clone();
    // These terminal nodes are interpreted below through the command capability. WASM has no process API.
    for node in &mut local.nodes {
        if node.kind == K::SolidcraftCommand {
            node.off = true
        }
    }
    let eval = evaluation::evaluate(&local, &|| false)?;
    let mut b = Builder {
        h,
        graph,
        eval: &eval,
        link: Link::default(),
        old,
        prepared: false,
        empty: existing.is_empty() && before["bodies"] == json!([]),
    };
    let mut found = false;
    for n in graph.nodes.iter().filter(|n| n.kind == K::Output && !n.off) {
        let source = *n
            .inputs
            .get("geometry")
            .ok_or("出力に形状をつないでください。")?;
        match b.make(source, 0) {
            Err(e) if e == PREPARED => b.prepared = true,
            made => drop(made?),
        }
        found = true;
    }
    if b.prepared {
        // Take back what the other outputs built; the next run makes everything in one go.
        let after = b.h.call("document.inspect", json!({}))?;
        let made = after["timeline"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|row| id(row, "id"))
            .collect::<R<Vec<_>>>()?
            .into_iter()
            .filter(|feature| !existing.contains(feature))
            .collect::<Vec<_>>();
        if !made.is_empty() {
            b.h.call("timeline.delete", json!({"features":made}))?;
        }
        return Ok(None);
    }
    if !found || b.link.steps.is_empty() {
        return Err("形状を「出力」に接続してください。".into());
    }
    if let Some(old) = old
        && old.steps.len() != b.link.steps.len()
    {
        return Err(UNSAFE.into());
    }
    let after = doc(b.h)?;
    let mut remaining = existing.clone();
    for row in after["timeline"].as_array().unwrap() {
        let feature = id(row, "id")?;
        if !remaining.remove(&feature) || old.is_some_and(|l| l.features.contains_key(&feature)) {
            if !row["warning"].is_null() {
                return Err(format!("履歴の警告: {}", row["warning"]));
            }
            b.link.features.insert(feature, fingerprint(b.h, feature)?);
        }
    }
    if !remaining.is_empty()
        || b.link.features.is_empty()
        || old.is_some_and(|l| l.features.len() != b.link.features.len())
    {
        return Err(UNSAFE.into());
    }
    Ok(Some(b.link))
}

struct Builder<'a, H> {
    h: &'a mut H,
    graph: &'a Graph,
    eval: &'a Evaluation,
    link: Link,
    old: Option<&'a Link>,
    prepared: bool,
    empty: bool,
}
fn tree(eval: &Evaluation, id: u64) -> R<&Tree> {
    match eval.outputs.get(&id) {
        Some(Ok(t)) => Ok(t),
        Some(Err(e)) => Err(format!("#{id} · {e}")),
        None => Err(format!("#{id} の結果がありません。")),
    }
}

fn scalar(n: &Node, k: &str, eval: &Evaluation) -> R<f64> {
    if let Some(&source) = n.inputs.get(k) {
        let mut values = tree(eval, source)?.branches.values().flatten();
        let x = values.next().ok_or("入力が空です。")?.number()?;
        if values.next().is_some() {
            return Err("単一の値を指定してください。".into());
        }
        return Ok(x);
    }
    n.params
        .get(k)
        .copied()
        .or_else(|| n.kind.spec().inputs.iter().find(|s| s.key == k)?.default)
        .ok_or_else(|| format!("{} の {k} がありません。", n.name))
}
fn names(v: &J, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| s.as_str().map(String::from))
        .collect()
}

impl<H: Host> Builder<'_, H> {
    fn emit(&mut self, cmd: &str, args: J) -> R<J> {
        if self.h.cancelled() || self.link.steps.len() >= 500 {
            return Err("中止、または 500 操作の上限に達しました。".into());
        }
        let reply = if let Some(old) = self.old {
            let step = old.steps.get(self.link.steps.len()).ok_or(UNSAFE)?;
            if step.command != cmd {
                return Err(UNSAFE.into());
            }
            if step.args != args {
                let feature = id(&step.reply, "feature").map_err(|_| UNSAFE)?;
                // Never retarget an operation by name, point, edge index or body order.
                let allowed: &[&str] = match cmd {
                    "solid.box" => &["corner", "length", "width", "height"],
                    "solid.sphere" => &["radius", "center"],
                    "solid.cylinder" => &["radius", "height", "base"],
                    "solid.extrude" => &["distance"],
                    "solid.revolve" => &["angle"],
                    "solid.move" => &["translate", "angle"],
                    "solid.scale" => &["factor", "factors"],
                    "solid.fillet" => &["radius"],
                    "solid.chamfer" => &["distance"],
                    "solid.shell" => &["thickness"],
                    "solid.coil" => &["diameter", "pitch", "section_size", "revolutions"],
                    "plastic.boss" => &["diameter", "height", "hole_diameter", "hole_depth"],
                    "solid.pattern.rectangular" => &["spacing1"],
                    "solid.pattern.circular" => &["angle"],
                    "solid.cell_grid" => &["size", "web", "depth"],
                    _ => return Err(UNSAFE.into()),
                };
                let mut previous = step.args.clone();
                for key in allowed {
                    if let Some(x) = args.get(*key) {
                        previous[*key] = x.clone();
                    }
                }
                if previous != args || !old.features.contains_key(&feature) {
                    return Err(UNSAFE.into());
                }
                self.h
                    .call(
                        "timeline.redefine",
                        json!({"feature":feature,"command":cmd,"params":args}),
                    )
                    .map_err(|e| format!("{UNSAFE} {e}"))?;
            }
            step.reply.clone()
        } else {
            let mut reply = self
                .h
                .call(cmd, args.clone())
                .map_err(|e| format!("{cmd} · {e}"))?;
            if let Some(o) = reply.as_object_mut() {
                o.remove("bodies");
                o.remove("ms");
            }
            reply
        };
        self.link.steps.push(Step {
            command: cmd.into(),
            args,
            reply: reply.clone(),
        });
        Ok(reply)
    }
    fn native(&mut self, cmd: &str, args: J) -> R<Vec<String>> {
        self.link.paths.insert("ネイティブ".into());
        let reply = self.emit(cmd, args)?;
        if let Some(w) = reply["warning"].as_str().filter(|s| !s.is_empty()) {
            return Err(format!("{cmd} · {w}"));
        }
        Ok(names(&reply, "created_bodies"))
    }
    fn script(&mut self, n: &Node, depth: usize) -> R<Vec<String>> {
        if !self.empty && self.old.is_none() {
            return Err(
                "既存の立体を保護するため、コマンドノードの初回実行は空の設計で行ってください。"
                    .into(),
            );
        }
        let inputs = ["a", "b", "c", "d"]
            .map(|k| -> R<Tree> {
                if let Some(&node) = n.inputs.get(k) {
                    Ok(tree(self.eval, node)?.clone())
                } else {
                    Ok(Tree::single(Value::Number(scalar(n, k, self.eval)?)))
                }
            })
            .into_iter()
            .collect::<R<Vec<_>>>()?;
        let mut results = Vec::new();
        for branch in nodes::data_tree::match_branches(&inputs)? {
            if branch.lists.iter().any(|xs| xs.is_empty()) {
                continue;
            }
            for i in 0..branch.lists.iter().map(|v| v.len()).max().unwrap_or(0) {
                let numbers = branch
                    .lists
                    .iter()
                    .map(|xs| xs[i.min(xs.len() - 1)].number())
                    .collect::<R<Vec<_>>>()?;
                let bodies = if let Some(&id) = n.inputs.get("breps") {
                    self.make(id, depth + 1)?
                } else {
                    Vec::new()
                };
                let mut made = bodies.clone();
                execute_script(&n.script, &bodies, &numbers, |cmd, args| {
                    // Manifest permission includes timeline.redefine only for our private replay.
                    if !matches!(
                        cmd.split('.').next(),
                        Some("solid" | "sheet" | "plastic" | "sketch" | "gear" | "model")
                    ) && cmd != "body.rename"
                    {
                        return Err("この操作は設計内では使えません。".into());
                    }
                    let r = self.emit(cmd, args)?;
                    made.extend(names(&r, "created_bodies"));
                    let removed = names(&r, "removed_bodies");
                    made.retain(|b| !removed.contains(b));
                    Ok(r)
                })?;
                results.extend(made);
            }
        }
        self.link.paths.insert("コマンド".into());
        Ok(results)
    }
    fn make(&mut self, node: u64, depth: usize) -> R<Vec<String>> {
        if depth > 48 {
            return Err("形状の接続が深すぎます。".into());
        }
        let n = get(self.graph, node)?;
        if n.off {
            return Err(format!("{} は無効です。", n.name));
        }
        if n.kind == K::SolidcraftCommand && n.baked.is_none() {
            return self.script(n, depth);
        }
        let t = tree(self.eval, node)?;
        if let Some(w) = self.eval.warnings.get(&node) {
            return Err(w.clone());
        }
        let param = |key: &str| scalar(n, key, self.eval);
        let xyz = || -> R<[f64; 3]> { Ok([param("x")?, param("y")?, param("z")?]) };
        let input = |key: &str| {
            n.inputs
                .get(key)
                .copied()
                .ok_or_else(|| format!("{} の {key} を接続してください。", n.name))
        };
        let count = t.branches.values().map(Vec::len).sum::<usize>();
        if count == 0 {
            return Err(format!("{} の結果は空です。", n.name));
        }
        let pattern = matches!(n.kind, K::LinearArray | K::RadialArray);
        let simple = n.baked.is_none()
            && n.kind
                .spec()
                .inputs
                .iter()
                .filter(|s| s.default.is_some())
                .all(|s| param(s.key).is_ok());
        if simple && (count == 1 || pattern && param("count")? == count as f64) {
            match n.kind {
                K::Box | K::ExactBox => {
                    let (w, d) = (param("width")?, param("depth")?);
                    return self.native("solid.box",json!({"corner":[-w/2.,-d/2.,0],"length":w,"width":d,"height":param("height")?}));
                }
                K::ExactCylinder | K::Cylinder => {
                    return self.native(
                        "solid.cylinder",
                        json!({"radius":param("radius")?,"height":param("height")?}),
                    );
                }
                K::ExactSphere | K::Sphere => {
                    return self.native(
                        "solid.sphere",
                        json!({"center":[0,0,0],"radius":param("radius")?}),
                    );
                }
                K::ExactMove | K::Move | K::Rotate | K::Scale | K::LinearArray | K::RadialArray
                    if !(n.kind == K::Scale && param("factor")? <= 0.) =>
                {
                    let mut bodies = self.make(
                        input(if n.kind == K::ExactMove {
                            "brep"
                        } else {
                            "geometry"
                        })?,
                        depth + 1,
                    )?;
                    if bodies.is_empty() {
                        return Err(UNSAFE.into());
                    }
                    match n.kind{
           K::Rotate=>{let axis=["X","Y","Z"].get(param("axis")? as usize).ok_or("軸が不正です。")?;
             self.native("solid.move",json!({"bodies":bodies,"angle":param("angle")?,"axis":axis,"origin":[0,0,0]}))?;}
           K::Scale=>{self.native("solid.scale",json!({"bodies":bodies,"factor":param("factor")?,"origin":[0,0,0]}))?;}
           K::LinearArray if count>1=>{
             let dir=xyz()?;let spacing=nodes::curve_geometry::norm(dir);
             bodies.extend(self.native("solid.pattern.rectangular",json!({"bodies":bodies,"dir1":dir,"count1":count,"spacing1":spacing}))?);
           }
           K::RadialArray if count>1=>bodies.extend(self.native("solid.pattern.circular",json!({"bodies":bodies,"axis":"Z","angle":param("angle")?,"count":count}))?),
           K::RadialArray|K::LinearArray=>(),
           _=>{self.native("solid.move",json!({"bodies":bodies,"translate":xyz()?}))?;}
          }
                    return Ok(bodies);
                }
                K::ExactUnion | K::ExactDifference | K::ExactIntersection => {
                    let target = self.make(input("brep")?, depth + 1)?;
                    let tools = self.make(input("other")?, depth + 1)?;
                    if target.len() != 1 || tools.len() != 1 {
                        return Err(UNSAFE.into());
                    }
                    let op = match n.kind {
                        K::ExactUnion => "join",
                        K::ExactDifference => "cut",
                        _ => "intersect",
                    };
                    self.native(
                        "solid.combine",
                        json!({"target":target[0],"tools":tools,"operation":op}),
                    )?;
                    return Ok(target);
                }
                K::ExactExtrude | K::ExactRevolve => {
                    let source = input("curve")?;
                    let c = get(self.graph, source)?;
                    if let Some(Value::Curve(curve)) =
                        tree(self.eval, source)?.branches.values().flatten().next()
                    {
                        let rev = n.kind == K::ExactRevolve;
                        let points = &curve.points;
                        let plane = if rev {
                            json!({"origin":[0,0,0],"x_dir":[1,0,0],"y_dir":[0,0,1]})
                        } else {
                            json!("XY")
                        };
                        let circle = c.kind == K::Circle && c.baked.is_none();
                        let straight = curve
                            .geometry
                            .as_ref()
                            .is_none_or(|g| g.as_nurbs().is_some_and(|a| a.degree() == 1));
                        if (straight || circle && !rev)
                            && points
                                .iter()
                                .all(|p| p[if rev { 1 } else { 2 }].abs() < 1e-9)
                        {
                            let name = format!("NODES-{}-{}", node, self.link.steps.len());
                            let sketch =
                                self.emit("sketch.create", json!({"name":name,"plane":plane}))?;
                            let name = sketch["name"].as_str().unwrap_or(&name);
                            if circle {
                                self.emit(
                                    "sketch.circle.center",
                                    json!({"center":[0,0],"radius":scalar(c,"radius",self.eval)?}),
                                )?;
                            } else {
                                let mut xy = points
                                    .iter()
                                    .map(|p| [p[0], p[if rev { 2 } else { 1 }]])
                                    .collect::<Vec<_>>();
                                if xy.first() == xy.last() {
                                    xy.pop();
                                }
                                self.emit("sketch.line",json!({"points":xy,"closed":true,"infer":false,"connect":false}))?;
                            }
                            self.emit("sketch.finish", json!({}))?;
                            return if rev {
                                self.native(
                                    "solid.revolve",
                                    json!({"sketch":name,"axis":"Z","angle":param("angle")?}),
                                )
                            } else {
                                self.native(
                                    "solid.extrude",
                                    json!({"sketch":name,"distance":param("height")?}),
                                )
                            };
                        }
                    }
                }
                _ => (),
            }
        }
        let mut bodies = Vec::new();
        let mut waiting = false;
        for v in t.branches.values().flatten() {
            let (ext, cmd, bytes) = match v {
                Value::Brep(b) => (
                    "step",
                    "file.insert_step",
                    nodes::kernel_bridge::step_export(&[b], &|| false)?.into_bytes(),
                ),
                Value::Mesh(m) => (
                    "3mf",
                    "file.insert_mesh",
                    nodes::stl_export::encode_3mf(std::slice::from_ref(m.as_ref()))?,
                ),
                _ => {
                    return Err(format!(
                        "{} は立体またはメッシュに変換して出力してください。",
                        n.name
                    ));
                }
            };
            let file = format!("nodes-{}.{}", hash(&bytes), ext);
            if self.old.is_none() {
                match self.h.read(&file)? {
                    Some(existing) if existing != bytes => {
                        return Err("交換ファイルが変更されています。".into());
                    }
                    Some(_) => (),
                    None => {
                        self.h.write(&file, &bytes)?;
                        waiting = true;
                    }
                }
            }
            if waiting {
                continue;
            }
            let mut args = json!({"path":format!("grant:sync/{file}")});
            if ext == "step" {
                args["link"] = json!(false);
                args["flatten"] = json!(true)
            }
            let reply = self.emit(cmd, args)?;
            bodies.extend(names(&reply, "created_bodies"));
            self.link.paths.insert(ext.to_uppercase());
        }
        if waiting {
            return Err(PREPARED.into());
        }
        Ok(bodies)
    }
}
