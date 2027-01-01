use super::*;

fn set(g: &mut Graph, id: u64, inputs: &[(&str, f64)]) {
    let n = g.node_mut(id).unwrap();
    for &(k, v) in inputs {
        n.params.insert(k.into(), v);
    }
}

pub fn example(key: &str) -> R<Project> {
    let mut g = Graph::default();
    let mut controls = Vec::new();
    let mut param = |g: &mut Graph, label: &str, value: f64| -> R<u64> {
        let id = g.add(K::Number, [0., controls.len() as f32 * 135.])?;
        controls.push(id);
        g.node_mut(id).unwrap().name = label.into();
        set(g, id, &[("value", value)]);
        Ok(id)
    };
    let (title, last) = match key {
        "ribs" => {
            let height = param(&mut g, "リブ高さ", 12.)?;
            let count = param(&mut g, "リブ本数", 5.)?;
            let rib = g.add(K::Box, [240., 0.])?;
            set(&mut g, rib, &[("width", 2.), ("depth", 60.)]);
            g.connect(height, rib, "height")?;
            let array = g.add(K::LinearArray, [480., 0.])?;
            set(&mut g, array, &[("x", 12.)]);
            g.connect(rib, array, "geometry")?;
            g.connect(count, array, "count")?;
            ("放熱リブ列", array)
        }
        "spacer" => {
            let width = param(&mut g, "外径半分", 12.)?;
            let hole = param(&mut g, "内径半分", 5.)?;
            let height = param(&mut g, "厚さ", 8.)?;
            let a = g.add(K::ExactCylinder, [250., 0.])?;
            let b = g.add(K::ExactCylinder, [250., 190.])?;
            for (n, r) in [(a, width), (b, hole)] {
                g.connect(r, n, "radius")?;
                g.connect(height, n, "height")?;
            }
            let diff = g.add(K::ExactDifference, [500., 0.])?;
            g.connect(a, diff, "brep")?;
            g.connect(b, diff, "other")?;
            ("中空スペーサー", diff)
        }
        "plate" => {
            let length = param(&mut g, "取付板の幅", 60.)?;
            let plate = g.add(K::ExactBox, [240., 0.])?;
            set(&mut g, plate, &[("depth", 30.), ("height", 4.)]);
            g.connect(length, plate, "width")?;
            ("取付板", plate)
        }
        key => {
            let preset = presets()
                .iter()
                .find(|t| t.id == key && t.bodies == 0)
                .ok_or("例を選んでください。")?;
            let n = g.add(K::SolidcraftCommand, [300., 0.])?;
            g.node_mut(n).unwrap().script = preset.script.clone();
            for (input, (label, value)) in &preset.numbers {
                let number = param(&mut g, label, *value)?;
                g.connect(number, n, input)?;
            }
            (preset.label.as_str(), n)
        }
    };
    let out = g.add(K::Output, [760., 0.])?;
    g.connect(last, out, "geometry")?;
    let mut project = Project::new(title, g);
    project.controls = controls;
    project.validate()?;
    Ok(project)
}
