//! Frame-indexed XPBD membrane/cloth mesh adapter. No rigid body world or global UI state.
use super::{
    MAX_PHYSICS_VERTICES, P, Stop, boundary_flags, cross, edge_map, len, pins, raw_check, sub, tick,
};
use crate::model::Mesh;
use crate::xpbd::{self, Distance, Goal, Settings, State};

#[derive(Clone, Copy, Debug)]
pub struct ClothConfig {
    pub frames: usize,
    pub settings: Settings,
    pub stretch_compliance: f64,
    pub area_compliance: f64,
    pub pin_boundary: bool,
    pub tension_only: bool,
}

const MAX_GOALS: usize = 300_000;
const TOTAL_WORK: usize = 60_000_000;

/// Replays a deterministic number of frames from the input mesh.
/// Edge length and per-face area targets are taken before moving anchors.
/// This is a membrane model, not a full bending or self-contact cloth model.
pub fn simulate(m: &Mesh, anchors: &[P], cfg: ClothConfig, stop: Stop) -> Result<Mesh, String> {
    if m.vertices.len() > MAX_PHYSICS_VERTICES
        || m.triangles.is_empty()
        || m.triangles.len() > MAX_GOALS
        || !(1..=300).contains(&cfg.frames)
        || !(1..=128).contains(&cfg.settings.iterations)
        || !(0.0..=1e9).contains(&cfg.stretch_compliance)
        || !(0.0..=1e9).contains(&cfg.area_compliance)
    {
        return Err("XPBD 布の設定またはメッシュの大きさが範囲外です。".into());
    }
    raw_check(m, stop)?;
    let edges = edge_map(&m.triangles, stop)?;
    let goal_count = edges.len().saturating_add(m.triangles.len());
    if goal_count > MAX_GOALS
        || m.vertices
            .len()
            .saturating_add(goal_count)
            .saturating_mul(cfg.settings.iterations)
            .saturating_mul(cfg.frames)
            > TOTAL_WORK
    {
        return Err(
            "XPBD 布の計算量が上限を超えています。フレーム数や分割数を減らしてください。".into(),
        );
    }
    let mut goals = Vec::with_capacity(goal_count);
    for (i, &(a, b)) in edges.keys().enumerate() {
        tick(i, stop)?;
        let (a, b) = (a as usize, b as usize);
        let rest = len(sub(m.vertices[a], m.vertices[b]));
        if a == b || rest <= 1e-12 {
            return Err("XPBD 布に長さゼロの辺があります。".into());
        }
        let d = Distance {
            a,
            b,
            rest,
            compliance: cfg.stretch_compliance,
        };
        goals.push(if cfg.tension_only {
            Goal::Cable(d)
        } else {
            Goal::Distance(d)
        });
    }
    for (i, t) in m.triangles.iter().enumerate() {
        tick(i, stop)?;
        let [a, b, c] = t.map(|v| v as usize);
        let area = 0.5
            * len(cross(
                sub(m.vertices[b], m.vertices[a]),
                sub(m.vertices[c], m.vertices[a]),
            ));
        if area <= 1e-18 || !area.is_finite() {
            return Err("XPBD 布に退化した面があります。".into());
        }
        goals.push(Goal::Area {
            vertices: [a, b, c],
            rest: area,
            compliance: cfg.area_compliance,
        });
    }
    let mut positions = m.vertices.clone();
    let boundary = boundary_flags(positions.len(), &edges);
    let pinned = pins(&mut positions, &boundary, cfg.pin_boundary, anchors, stop)?;
    let weights: Vec<_> = pinned
        .iter()
        .map(|&fixed| if fixed { 0.0 } else { 1.0 })
        .collect();
    let mut state = State {
        velocities: vec![[0.0; 3]; positions.len()],
        positions,
        frame: 0,
    };
    for frame in 0..cfg.frames {
        tick(frame, stop)?;
        xpbd::step_goals(&mut state, &weights, &goals, cfg.settings, stop)?;
    }
    crate::engine::cancelled(stop)?;
    let mut result = m.clone();
    result.vertices = state.positions;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle() -> Mesh {
        Mesh {
            vertices: vec![[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]],
            triangles: vec![[0, 1, 2]],
        }
    }

    fn config() -> ClothConfig {
        ClothConfig {
            frames: 30,
            settings: Settings {
                dt: 0.01,
                iterations: 8,
                gravity: [0.0, 0.0, -9.81],
                damping: 0.02,
                floor: Some(0.0),
                friction: 0.2,
            },
            stretch_compliance: 1e-4,
            area_compliance: 1e-4,
            pin_boundary: false,
            tension_only: false,
        }
    }

    #[test]
    fn replay_keeps_pin_and_topology() {
        let m = triangle();
        let a = simulate(&m, &[m.vertices[0]], config(), &|| false).unwrap();
        let b = simulate(&m, &[m.vertices[0]], config(), &|| false).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.triangles, m.triangles);
        assert_eq!(a.vertices[0], m.vertices[0]);
        assert!(a.vertices[1][2] < m.vertices[1][2]);
        assert!(
            a.vertices
                .iter()
                .all(|p| p[2] >= 0.0 && p.iter().all(|v| v.is_finite()))
        );
    }

    #[test]
    fn invalid_mesh_and_cancel_rejected() {
        let m = triangle();
        assert!(simulate(&m, &[], config(), &|| true).is_err());
        let mut bad = m.clone();
        bad.triangles[0][2] = 999;
        assert!(simulate(&bad, &[], config(), &|| false).is_err());
    }
}
