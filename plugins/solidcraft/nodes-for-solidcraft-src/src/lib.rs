//! Design-owned NODES workspace. A single host call contains every edit including storage.set.
#[cfg(any(test, feature = "canvas"))]
mod canvas;
#[path = "../../evaluation.rs"]
mod evaluation;
mod examples;
#[cfg(target_family = "wasm")]
mod plugin;
mod run;
#[cfg(test)]
mod tests;
mod view;

use nodes::{
    model::{Graph, InputSpec, Node, NodeKind as K},
    persistence::Project,
    solidcraft_link::presets,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value as J, json};
use sha2::{Digest, Sha256};

type R<T> = Result<T, String>;
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
fn string<'a>(p: &'a J, key: &str) -> R<&'a str> {
    p[key]
        .as_str()
        .ok_or_else(|| format!("「{key}」を入力してください。"))
}
fn id(p: &J, key: &str) -> R<u64> {
    p[key]
        .as_u64()
        .or_else(|| p[key].as_str()?.parse().ok())
        .ok_or_else(|| format!("「{key}」の番号を確認してください。"))
}
fn get(graph: &Graph, id: u64) -> R<&Node> {
    graph
        .node(id)
        .ok_or_else(|| format!("#{id} が見つかりません。"))
}

pub trait Host {
    fn call(&mut self, command: &str, args: J) -> R<J>;
    fn read(&self, path: &str) -> R<Option<Vec<u8>>>;
    fn write(&mut self, path: &str, bytes: &[u8]) -> R<()>;
    fn cancelled(&self) -> bool {
        false
    }
}

#[derive(Serialize, Deserialize)]
struct SyncPoint {
    file: String,
    disk: String,
    local: String,
}

#[derive(Serialize, Deserialize)]
pub struct State {
    project: Project,
    auto: bool,
    selected: Option<(u64, String)>,
    sync: Option<SyncPoint>,
    link: Option<run::Link>,
    status: String,
}

impl Default for State {
    fn default() -> Self {
        Self::new(Project::new("NODES", Graph::default()))
    }
}

pub fn parameters(project: &Project) -> Vec<(&Node, InputSpec, f64)> {
    let mut rows = Vec::new();
    for node in &project.graph.nodes {
        if node.baked.is_some() || node.off {
            continue;
        }
        for s in node.kind.spec().inputs {
            if let Some(default) = s.default
                && !node.inputs.contains_key(s.key)
            {
                let spec = if node.kind == K::Number {
                    project.graph.number_control_spec(node.id).unwrap_or(*s)
                } else {
                    *s
                };
                rows.push((
                    node,
                    InputSpec { key: s.key, ..spec },
                    node.params.get(s.key).copied().unwrap_or(default),
                ));
            }
        }
    }
    rows
}

/// Nodes matching `query`, at most 160. `current` stays available even when it does not match:
/// SolidCraft refuses a value outside this list, and a script gives `kind` without a query.
pub fn choices(query: &str, current: &str) -> Vec<J> {
    const LIMIT: usize = 160;
    let query = query.trim().to_lowercase();
    let mut result = Vec::new();
    for &k in K::all() {
        let s = k.spec();
        let id = serde_json::to_value(k).unwrap_or_default();
        let found = result.len() < LIMIT
            && format!("{} {} {} {}", s.label, s.category, s.keywords, id)
                .to_lowercase()
                .contains(&query);
        if found || id == current {
            result.push(json!({"const":id,"title":format!("{} · {}",s.label,s.category)}));
        }
    }
    result
}

/// The most bytes the design keeps for the graph, under the host's 1 MiB for one call.
const MAX_DOCUMENT: usize = 900_000;

impl State {
    fn new(project: Project) -> Self {
        let selected = parameters(&project)
            .first()
            .map(|(n, s, _)| (n.id, s.key.into()));
        Self {
            project,
            selected,
            auto: false,
            sync: None,
            link: None,
            status: "未実行".into(),
        }
    }
    pub fn load(host: &mut impl Host) -> R<Self> {
        let v = host.call("storage.get", json!({}))?;
        let doc = &v["document"];
        if doc.is_null() || doc == &json!({}) {
            return Ok(Self::default());
        }
        let state: Self = serde_json::from_value(doc.clone())
            .map_err(|e| format!("保存データを読み取れません。{e}"))?;
        state.project.validate()?;
        Ok(state)
    }
    fn local(&self) -> R<String> {
        serde_json::to_vec(&self.project)
            .map(|b| hash(&b))
            .map_err(|e| e.to_string())
    }
    fn transfer(&mut self, h: &mut impl Host, p: &J, export: bool) -> R<()> {
        let file = string(p, "file")?;
        if !file.ends_with(".morph")
            || file.len() > 128
            || file.starts_with('.')
            || file.contains(['/', '\\', ':'])
        {
            return Err("共有フォルダー直下の .morph ファイル名を指定してください。".into());
        }
        let current = h.read(file)?;
        let same = self.sync.as_ref().filter(|s| s.file == file);
        let disk = if export {
            if let Some(ref bytes) = current
                && !same.is_some_and(|s| s.disk == hash(bytes))
            {
                return Err(
                    "外部の版と競合しています。別名で保存するか、外部の版を読み込んでください。"
                        .into(),
                );
            }
            let bytes = serde_json::to_vec_pretty(&self.project).map_err(|e| e.to_string())?;
            h.write(file, &bytes)?;
            hash(&bytes)
        } else {
            if let Some(last) = same
                && last.local != self.local()?
            {
                return Err("設計内にも変更があります。先に別名で書き出してください。".into());
            }
            let bytes = current.ok_or("共有ファイルがありません。")?;
            let mut next = Self::new(evaluation::read(&bytes)?);
            next.link = self.link.take();
            *self = next;
            hash(&bytes)
        };
        self.sync = Some(SyncPoint {
            file: file.into(),
            disk,
            local: self.local()?,
        });
        Ok(())
    }
    fn set(&mut self, node: u64, key: &str, value: f64) -> R<()> {
        let (_, s, _) = parameters(&self.project)
            .into_iter()
            .find(|(n, s, _)| n.id == node && s.key == key)
            .ok_or("配線済みか、編集できない入力です。")?;
        if !(s.min..=s.max).contains(&value) || s.integer && value.fract() != 0. {
            return Err(format!(
                "{} は {} ～ {} の{}値を指定してください。",
                s.label,
                s.min,
                s.max,
                if s.integer { "整数" } else { "数" }
            ));
        }
        self.project
            .graph
            .node_mut(node)
            .unwrap()
            .params
            .insert(key.into(), value);
        self.selected = Some((node, key.into()));
        Ok(())
    }
    fn edit_panel(&mut self, p: &J) -> R<bool> {
        if let Some(row) = p["row"].as_str() {
            if let Some((node, key)) = row.split_once('/') {
                let node = node.parse().map_err(|_| "番号が不正です。")?;
                if parameters(&self.project)
                    .iter()
                    .any(|(n, s, _)| n.id == node && s.key == key)
                {
                    self.selected = Some((node, key.into()));
                }
            }
            return Ok(false);
        }
        let v = &p["value"];
        let path = string(p, "path")?;
        if path == "/edit/auto" {
            self.auto = v["flag"].as_bool().ok_or("自動更新の値がありません。")?;
            return Ok(false);
        }
        let (node, key) = self.selected.clone().ok_or("入力を選んでください。")?;
        let (_, s, x) = parameters(&self.project)
            .into_iter()
            .find(|(n, s, _)| n.id == node && s.key == key)
            .ok_or("もう一度入力を選んでください。")?;
        let value = match path {
            "/edit/value" => v["number"]
                .as_f64()
                .or_else(|| v["integer"].as_f64())
                .ok_or("数値を指定してください。")?,
            "/edit/toggle" if s.integer && s.min == 0. && s.max == 1. => {
                if v["flag"] == true {
                    1.
                } else {
                    0.
                }
            }
            "/edit/axis" if key == "axis" && s.min == 0. && s.max == 2. => match v["text"].as_str()
            {
                Some("X") => 0.,
                Some("Y") => 1.,
                Some("Z") => 2.,
                _ => return Err("軸を選んでください。".into()),
            },
            "/edit/step" => {
                x + match v["text"].as_str() {
                    Some("＋") => s.step,
                    Some("−") => -s.step,
                    _ => return Ok(false),
                }
            }
            _ => return Err("この入力は数値欄で変更してください。".into()),
        };
        self.set(node, &key, value)?;
        Ok(true)
    }
    pub fn apply(&mut self, h: &mut impl Host, entry: &str, p: &J) -> R<J> {
        #[cfg(any(test, feature = "canvas"))]
        if entry == "panel" && p["path"] == "canvas" {
            let (entry, p) = canvas::entry(&self.project, string(&p["value"], "text")?)?;
            return self.apply(h, entry, &p);
        }
        let mut changed = true;
        let g = &mut self.project.graph;
        match entry {
            "refresh" => return Ok(self.summary()),
            "new" | "example" => {
                if self.link.is_some() {
                    return Err("実行中の形状をベイクしてからグラフを切り替えてください。".into());
                }
                *self = if entry == "new" {
                    Self::default()
                } else {
                    Self::new(examples::example(string(p, "example")?)?)
                };
            }
            "add" => {
                let kind: K = serde_json::from_value(p["kind"].clone())
                    .map_err(|_| "検索してノードを選んでください。")?;
                let i = g.nodes.len();
                let place = |key: &str, free: f32| p[key].as_f64().map_or(free, |v| v as f32);
                let at = [
                    place("x", (i % 5) as f32 * 240.),
                    place("y", (i / 5) as f32 * 250.),
                ];
                let nid = g.add(kind, at)?;
                let n = g.node_mut(nid).unwrap();
                if let Some(name) = p["name"].as_str().filter(|s| !s.is_empty()) {
                    n.name = name.into()
                }
                if kind == K::SolidcraftCommand {
                    if let Some(preset) = presets().iter().find(|t| p["preset"] == t.id) {
                        n.script = preset.script.clone();
                        for (key, (_, v)) in &preset.numbers {
                            n.params.insert(key.clone(), *v);
                        }
                    }
                    if let Some(script) = p["script"].as_str().filter(|s| !s.is_empty()) {
                        n.script = script.into()
                    }
                }
                self.selected = parameters(&self.project)
                    .into_iter()
                    .find(|(n, _, _)| n.id == nid)
                    .map(|(_, s, _)| (nid, s.key.into()));
            }
            "connect" => g.connect(id(p, "from")?, id(p, "to")?, string(p, "input")?)?,
            "disconnect" => {
                let to = id(p, "to")?;
                get(g, to)?;
                g.disconnect(to, string(p, "input")?)
            }
            "delete" => {
                let nid = id(p, "node")?;
                get(g, nid)?;
                g.remove_nodes_checked(&[nid].into())?;
                self.selected = None
            }
            "move" => {
                let node = g.node_mut(id(p, "id")?).ok_or("ノードが見つかりません。")?;
                let place = |key: &str| p[key].as_f64().map(|v| v as f32);
                node.position = [place("x"), place("y")].map(|v| v.unwrap_or_default());
                changed = false;
            }
            "set" => self.set(
                id(p, "node")?,
                string(p, "input")?,
                p["value"].as_f64().ok_or("数値を指定してください。")?,
            )?,
            "panel" => changed = self.edit_panel(p)?,
            "import" | "export" => {
                self.transfer(h, p, entry == "export")?;
                changed = entry == "import";
            }
            "run" | "bake" => changed = false,
            _ => return Err("操作が不明です。".into()),
        }
        self.project.validate()?;
        if changed {
            self.status = "変更あり · 未実行".into()
        }
        if matches!(entry, "run" | "bake")
            || entry == "example" && p["run"] == true
            || changed && self.auto && matches!(entry, "panel" | "set")
        {
            let built = run::build(h, &self.project.graph, &mut self.link)?;
            if let Some(link) = self.link.as_ref().filter(|_| built) {
                self.status = link.summary();
            } else {
                self.status = run::PREPARED.into();
            }
            if built && entry == "bake" {
                self.link = None;
                self.auto = false;
                self.status.push_str(" · ベイク済み");
            }
        }
        #[cfg_attr(not(feature = "canvas"), expect(unused_mut))]
        let mut document = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        // SolidCraft shows this again after an undo, a redo or opening the design.
        // A graph so large that both don't fit is kept without it; 再表示 shows it then.
        #[cfg(feature = "canvas")]
        {
            let panels = view::panels(self);
            if document.to_string().len() + panels.to_string().len() < MAX_DOCUMENT {
                document["solidcraft_panels"] = panels;
            }
        }
        if document.to_string().len() > MAX_DOCUMENT {
            return Err("設計内データが 900 KB を超えました。グラフを分割してください。".into());
        }
        h.call("storage.set", json!({"document":document}))?;
        Ok(self.summary())
    }
    fn summary(&self) -> J {
        json!({"nodes":self.project.graph.nodes.len(),"status":self.status,"auto":self.auto,"linked":self.link.is_some(),"next_id":self.project.graph.next_id})
    }
}
