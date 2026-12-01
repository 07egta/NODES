use solidcraft_geom::Vec3;
use solidcraft_kernel::{box_solid, measure, step_export, step_import};

fn scale_direction_ratios(source: &str, scale: f64) -> String {
    let mut count = 0;
    let mut res = String::new();
    for line in source.lines() {
        if let Some((lhs, rest)) = line.split_once("=DIRECTION('',(") {
            let xyz = rest
                .strip_suffix("));")
                .unwrap()
                .split(',')
                .map(|x| x.parse::<f64>().unwrap());
            let ratios = xyz
                .map(|x| format!("{:e}", scale * x))
                .collect::<Vec<_>>()
                .join(",");
            res.push_str(&format!("{lhs}=DIRECTION('',({ratios}));"));
            count += 1;
        } else {
            res.push_str(line);
        }
        res.push('\n');
    }
    assert!(count > 4);
    res
}

#[test]
fn dimensionless_direction_magnitude_does_not_change_imported_geometry() {
    let b = box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).unwrap();
    let text = step_export(&[&b], "ratio scale").unwrap();
    for scale in [1.0, 1e-15, 1e12, 1e250, 1e-250] {
        let doc = step_import(&scale_direction_ratios(&text, scale))
            .unwrap_or_else(|e| panic!("{scale:e}: {e}"));
        let [item] = doc.bodies.as_slice() else {
            panic!("{:?}", doc.warnings)
        };
        assert!(item.closed && item.file_faces == 6 && doc.warnings.is_empty());
        let m = measure(&item.body).unwrap();
        assert!((m.volume - 6000.0).abs() < 1e-9);
        assert!(m.bbox.max.dist(Vec3::new(10., 20., 30.)) < 1e-12);
        assert!(m.bbox.min.dist(Vec3::ZERO) < 1e-12);
    }
}

#[test]
fn zero_direction_is_still_not_accepted() {
    let b = box_solid(Vec3::ZERO, Vec3::new(10., 20., 30.)).unwrap();
    let text = step_export(&[&b], "zero ratio").unwrap();
    assert!(step_import(&scale_direction_ratios(&text, 0.0)).is_err());
}
