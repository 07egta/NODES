//! Generate a 120 x 80 mm laser-cut panel with a central opening and four
//! mounting slots. stdout is SVG; stderr is the area and validation report.
//! cargo run --locked --example laser_cut_panel > panel.svg
use nodes::planar_region::{Boolean, Fill, Grid, Point2, Region};
use std::fmt::Write as _;

fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Vec<Point2> {
    vec![
        [x, y],
        [x + width, y],
        [x + width, y + height],
        [x, y + height],
    ]
}

fn main() -> Result<(), String> {
    let grid = Grid::new(0.001)?;
    let cancel = || false;
    let plate = Region::from_contours(
        grid,
        &[rectangle(0., 0., 120., 80.)],
        Fill::NonZero,
        &cancel,
    )?;
    let cutouts = Region::from_contours(
        grid,
        &[
            rectangle(40., 30., 40., 20.),
            rectangle(5., 5., 5., 5.),
            rectangle(110., 5., 5., 5.),
            rectangle(110., 70., 5., 5.),
            rectangle(5., 70., 5., 5.),
        ],
        Fill::NonZero,
        &cancel,
    )?;
    let panel = plate.boolean(&cutouts, Boolean::Difference, &cancel)?;
    if !panel.boundary_report().disjoint_loops() || (panel.area() - 8700.).abs() > 1e-8 {
        return Err("Panel boundary or area mismatch".into());
    }
    let mesh = panel.triangulate(&cancel)?;
    let mut path = String::new();
    for ring in panel.contours() {
        let mut points = ring.into_iter();
        let [x, y] = points.next().ok_or("Empty contour")?;
        write!(path, "M {x:.3} {:.3} ", 80. - y).map_err(|e| e.to_string())?;
        for [x, y] in points {
            write!(path, "L {x:.3} {:.3} ", 80. - y).map_err(|e| e.to_string())?;
        }
        path.push_str("Z ");
    }
    println!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="120mm" height="80mm" viewBox="0 0 120 80"><path d="{path}" fill="none" stroke="black" stroke-width="0.05"/></svg>"#
    );
    eprintln!(
        "Nominal area {:.3} mm², {} triangles; no kerf compensation",
        panel.area(),
        mesh.triangles.len()
    );
    Ok(())
}
