//! Bill-of-materials summary for named meshes (#1248).
//!
//! Items with the same name are grouped into one row. The row counts the
//! instances; its size and volume come from the first instance, so the
//! caller should give identical parts the same name. Sizes are mm and the
//! volume is the absolute signed volume of a closed mesh, in mm³.

use crate::mesh_fabrication::signed_volume;
use crate::model::Mesh;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct BomRow {
    pub name: String,
    pub count: usize,
    pub size_mm: [f64; 3],
    pub volume_mm3: f64,
}

/// Groups `items` (name, mesh) by name in first-appearance order.
pub fn bill_of_materials(
    items: &[(&str, &Mesh)],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<BomRow>, String> {
    let mut rows: Vec<BomRow> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    for (name, mesh) in items {
        if stop() {
            return Err("キャンセルされました。".into());
        }
        if let Some(&i) = index.get(name) {
            rows[i].count += 1;
            continue;
        }
        index.insert(name, rows.len());
        rows.push(BomRow {
            name: (*name).to_string(),
            count: 1,
            size_mm: extent(mesh)?,
            volume_mm3: signed_volume(mesh, stop)?.abs(),
        });
    }
    Ok(rows)
}

fn extent(mesh: &Mesh) -> Result<[f64; 3], String> {
    let mut it = mesh.vertices.iter();
    let Some(first) = it.next() else {
        return Ok([0.0; 3]);
    };
    let (mut lo, mut hi) = (*first, *first);
    for p in it {
        if !p.iter().all(|v| v.is_finite()) {
            return Err("座標が有限値ではありません。".into());
        }
        for a in 0..3 {
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    Ok([hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]])
}

/// Plain-text table with aligned columns, for display.
pub fn to_text(rows: &[BomRow]) -> String {
    let mut out = String::from("名前\t個数\t寸法(mm)\t体積(mm3)\n");
    for r in rows {
        out.push_str(&format!(
            "{}\t{}\t{:.3} x {:.3} x {:.3}\t{:.3}\n",
            r.name, r.count, r.size_mm[0], r.size_mm[1], r.size_mm[2], r.volume_mm3
        ));
    }
    out
}

/// CSV with a header line. Fields containing a comma, quote or newline are quoted.
pub fn to_csv(rows: &[BomRow]) -> String {
    let mut out = String::from("名前,個数,幅mm,奥行mm,高さmm,体積mm3\n");
    for r in rows {
        out.push_str(&format!(
            "{},{},{:.3},{:.3},{:.3},{:.3}\n",
            csv_field(&r.name),
            r.count,
            r.size_mm[0],
            r.size_mm[1],
            r.size_mm[2],
            r.volume_mm3
        ));
    }
    out
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}
