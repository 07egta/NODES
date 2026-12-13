//! Transactional sketch editing for NODES and downstream feature tools.
//! Uses the existing SolidCraft numerical/constructive solver; no duplicate kernel.
use super::parse_with_sources;
use solidcraft_geom::Vec2;
use solidcraft_sketch::{
    Budget, CONSISTENT, ConstraintKind, DimensionConflict, NumericalOutcome, Sketch, SolveReport,
    conflicting_dimensions, constraint_residual, flips_from_stored, move_point_towards, solve,
    solve_after_edit,
};
use std::collections::{BTreeMap, BTreeSet};

/// Outcome of a full transactional solve. Redundancy is orthogonal to freedom: see
/// the report's redundant IDs (analysis is bounded for large components).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SketchSolveState {
    FullyConstrained,
    UnderConstrained,
    ConflictingDimensions,
    OrientationRejected,
    ComponentTooLarge,
    Unresolved,
}

/// An attempted solve. A rejected attempt never changes the session's stored sketch.
/// Its report describes the attempted solve, not necessarily the retained geometry.
#[derive(Debug)]
pub struct SolveAttempt {
    pub committed: bool,
    pub report: SolveReport,
    /// Proven incompatible literal dimensions on a rejected candidate, if any.
    /// Other failed solves remain unresolved rather than proven impossible.
    pub conflicts: Vec<DimensionConflict>,
}

impl SolveAttempt {
    pub fn state(&self) -> SketchSolveState {
        if self.committed {
            if self.report.dof == 0 {
                SketchSolveState::FullyConstrained
            } else {
                SketchSolveState::UnderConstrained
            }
        } else if !self.conflicts.is_empty() {
            SketchSolveState::ConflictingDimensions
        } else if self.report.oversized.is_some() {
            SketchSolveState::ComponentTooLarge
        } else if !self.report.folded.is_empty() {
            SketchSolveState::OrientationRejected
        } else {
            SketchSolveState::Unresolved
        }
    }

    /// Rank-based local degrees of freedom; absent for rejected attempts.
    pub fn dof(&self) -> Option<usize> {
        self.committed.then_some(self.report.dof)
    }
}

/// A constraint's origin and residual on the currently retained geometry.
/// A reference dimension has no residual because it does not constrain the sketch.
#[derive(Clone, Debug)]
pub struct ConstraintDiagnostic {
    pub id: String,
    pub source_line: Option<usize>,
    pub residual: Option<f64>,
}

/// Runtime editing session. Constraint IDs remain stable within one session; reparsing a
/// different source text can generate different IDs. The original text is not rewritten.
#[derive(Clone)]
pub struct SketchSession {
    sketch: Sketch,
    sources: BTreeMap<String, usize>,
    solved: bool,
}

impl SketchSession {
    /// Parse a sketch without claiming it is satisfiable.
    pub fn from_text(text: &str) -> Result<Self, String> {
        let (sketch, sources) = parse_with_sources(text)?;
        Ok(Self {
            sketch,
            sources,
            solved: false,
        })
    }

    /// Typed entry point for direct CAD and other callers using the same solver as nodes.
    /// Use a Sketch built through the model's validated constructors. This is not a
    /// validator for arbitrary deserialized or manually corrupted Sketch internals.
    pub fn from_sketch(sketch: Sketch) -> Self {
        Self {
            sketch,
            sources: BTreeMap::new(),
            solved: false,
        }
    }

    /// Return the retained (never a rejected candidate) typed geometry to the owner.
    pub fn into_sketch(self) -> Sketch {
        self.sketch
    }

    pub fn sketch(&self) -> &Sketch {
        &self.sketch
    }

    pub fn is_solved(&self) -> bool {
        self.solved
    }

    pub fn source_line(&self, id: &str) -> Option<usize> {
        self.sources.get(id).copied()
    }

    pub fn diagnostic(&self, id: &str) -> Option<ConstraintDiagnostic> {
        let ci = self.sketch.constraints.iter().position(|c| c.id == id)?;
        Some(ConstraintDiagnostic {
            id: id.to_owned(),
            source_line: self.source_line(id),
            residual: constraint_residual(&self.sketch, ci).filter(|r| r.is_finite()),
        })
    }

    fn finish(&mut self, candidate: Sketch, report: SolveReport) -> SolveAttempt {
        let committed = report.keeps_orientation() && report.max_residual.is_finite();
        let conflicts = if committed {
            Vec::new()
        } else {
            conflicting_dimensions(&candidate)
        };
        if committed {
            self.sketch = candidate;
            self.solved = true;
        }
        SolveAttempt {
            committed,
            report,
            conflicts,
        }
    }

    pub fn solve(&mut self) -> SolveAttempt {
        let mut candidate = self.sketch.clone();
        let report = solve(&mut candidate);
        self.finish(candidate, report)
    }

    /// Update a batch of driving dimensions by ID (millimetres or radians).
    /// Validate all changes first, then use continuation from the last solved state.
    /// Duplicate IDs, reference dimensions and externally driven dimensions are rejected.
    pub fn edit_dimensions(&mut self, changes: &[(&str, f64)]) -> Result<SolveAttempt, String> {
        if !self.solved {
            return Err("寸法変更の前にスケッチを解いてください。".into());
        }
        if changes.len() > self.sketch.constraints.len() {
            return Err("寸法変更が多すぎます。".into());
        }
        let mut candidate = self.sketch.clone();
        let old = candidate.driving_values();
        let stored: Vec<Vec2> = self.sketch.points.iter().map(|p| p.pos).collect();
        let mut seen = BTreeSet::new();
        for &(id, value) in changes {
            if !seen.insert(id) {
                return Err(format!("寸法 {id} が重複しています。"));
            }
            let c = candidate
                .constraints
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or_else(|| format!("寸法 {id} が見つかりません。"))?;
            if !c.kind.is_dimension() || c.driven || c.param.is_some() {
                return Err(format!("{id} は直接変更できる駆動寸法ではありません。"));
            }
            c.kind.set_value(value);
        }
        for c in &candidate.constraints {
            candidate.validate(&c.kind).map_err(|e| e.to_string())?;
        }
        let report = solve_after_edit(&mut candidate, &old, Some(&stored));
        Ok(self.finish(candidate, report))
    }

    /// Evaluate bounded NODES expressions with caller-supplied x/y/z/w, then edit
    /// the resulting dimensions atomically. Expressions are not persisted or evaluated
    /// automatically on future changes. An expression's result uses mm or radians.
    pub fn edit_expressions(
        &mut self,
        changes: &[(&str, &str)],
        vars: [f64; 4],
    ) -> Result<SolveAttempt, String> {
        if changes.len() > self.sketch.constraints.len() || vars.iter().any(|v| !v.is_finite()) {
            return Err("式の入力が無効です。".into());
        }
        let values = changes
            .iter()
            .map(|&(id, expression)| Ok((id, crate::expr::parse(expression)?.eval(vars)?)))
            .collect::<Result<Vec<_>, String>>()?;
        self.edit_dimensions(&values)
    }

    /// Move toward the cursor only in feasible freedom. A bounded frame may move
    /// part of the way; false means no accepted move. Work budget is not a deadline.
    pub fn drag_point(&mut self, id: &str, target: Vec2, max_step: f64) -> Result<bool, String> {
        if !self.solved {
            return Err("ドラッグの前にスケッチを解いてください。".into());
        }
        let p = self
            .sketch
            .resolve_point(id)
            .ok_or_else(|| format!("点 {id} が見つかりません。"))?;
        let mut candidate = self.sketch.clone();
        let mut budget = Budget::frame();
        let moved = move_point_towards(
            &mut candidate,
            p,
            target,
            max_step,
            Some(&mut budget),
            |previous, next| flips_from_stored(next, previous).is_empty(),
        );
        if moved && flips_from_stored(&candidate, &self.sketch).is_empty() {
            self.sketch = candidate;
            return Ok(true);
        }
        Ok(false)
    }

    /// Provable contradictions between identical scalar distance/length/radius
    /// equations in the stored sketch. Compare the extrema, not merely adjacent
    /// constraints. This is a deliberately incomplete certificate: other coupled
    /// constraints or differing kinds can also be incompatible.
    pub fn confirmed_dimension_conflicts(&self) -> Vec<(&str, &str)> {
        type Extrema<'a> = ((f64, &'a str), (f64, &'a str));
        let mut ranges: BTreeMap<(u8, usize, usize), Extrema<'_>> = BTreeMap::new();
        for constraint in &self.sketch.constraints {
            if constraint.driven {
                continue;
            }
            let (key, value) = match constraint.kind {
                ConstraintKind::Distance { p, q, value } => ((0, p.min(q), p.max(q)), value),
                ConstraintKind::DistanceX { p, q, value } => ((1, p.min(q), p.max(q)), value),
                ConstraintKind::DistanceY { p, q, value } => ((2, p.min(q), p.max(q)), value),
                ConstraintKind::Length { l, value } => ((3, l, 0), value),
                ConstraintKind::Radius { c, value } => ((4, c, 0), value),
                ConstraintKind::Diameter { c, value } => ((5, c, 0), value),
                _ => continue,
            };
            if !value.is_finite() {
                continue;
            }
            let entry = (value, constraint.id.as_str());
            let (min, max) = ranges.entry(key).or_insert((entry, entry));
            if value < min.0 {
                *min = entry;
            }
            if value > max.0 {
                *max = entry;
            }
        }
        ranges
            .into_values()
            .filter_map(|(min, max)| (max.0 - min.0 > 2.0 * CONSISTENT).then_some((min.1, max.1)))
            .collect()
    }

    /// Names violated/turned constraints and their original lines. Failure to
    /// converge is not a proof that the dimensions are mathematically inconsistent.
    pub fn failure_message(&self, attempt: &SolveAttempt) -> String {
        let report = &attempt.report;
        // A rejected dimension edit retains the old sketch, so do not infer
        // contradictions in the attempted edit from its retained dimensions.
        let confirmed = if !self.solved && !attempt.committed {
            self.confirmed_dimension_conflicts()
        } else {
            Vec::new()
        };
        let why = if let Some(n) = report.oversized {
            format!("連結した未知数が {n} 個あり、ソルバーの上限を超えています")
        } else if !report.folded.is_empty() {
            "形状の向きが反転するため変更を拒否しました".to_owned()
        } else if !confirmed.is_empty() {
            let pairs = confirmed
                .iter()
                .map(|(a, b)| format!("{a} / {b}"))
                .collect::<Vec<_>>()
                .join("、");
            format!("矛盾を確認: 同じ寸法に異なる値が指定されています ({pairs})")
        } else if let Some(conflict) = attempt.conflicts.first() {
            // Proven on the rejected candidate itself (also covers rejected edits).
            format!(
                "同じ測定量に矛盾する駆動寸法 {}={} / {}={}",
                conflict.first_id, conflict.first_value, conflict.second_id, conflict.second_value
            )
        } else if report.numerical_outcome() == NumericalOutcome::Unresolved {
            "未収束（矛盾の可能性・特異な配置・初期値を確認してください。矛盾の証明ではありません）"
                .to_owned()
        } else {
            "数値解を採用できませんでした".to_owned()
        };
        let mut seen = BTreeSet::new();
        let conflict_ids = attempt
            .conflicts
            .iter()
            .flat_map(|c| [&c.first_id, &c.second_id]);
        let lines: Vec<_> = report
            .failing
            .iter()
            .chain(&report.folded)
            .map(String::as_str)
            .chain(conflict_ids.map(String::as_str))
            .chain(confirmed.iter().flat_map(|&(a, b)| [a, b]))
            .filter(|id| seen.insert(*id))
            .filter_map(|id| {
                self.source_line(id)
                    .map(|line| format!("{line} 行目 ({id})"))
            })
            .collect();
        format!(
            "拘束を満たせませんでした（{}; 最大残差 {:.3e}; 反復 {} 回）。確認候補: {}。",
            why,
            report.max_residual,
            report.iterations,
            if lines.is_empty() {
                "拘束・初期配置・規模を確認".to_owned()
            } else {
                lines.join("、")
            }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mechanical_plate_with_dimensioned_hole() -> Result<(), String> {
        let mut session = SketchSession::from_text(
            "rect r 0 0 39.9 19.8\nfix r.p0\nlength r.b 40\nlength r.r 20\n\
             circle hole 19.7 10.2 3.8\ndx r.p0 hole.center 20\ndy r.p0 hole.center 10\nradius hole 4",
        )?;
        let attempt = session.solve();
        assert!(attempt.committed, "{:?}", attempt.report);
        assert_eq!(attempt.dof(), Some(0));
        let sk = session.sketch();
        let corner = sk
            .resolve_point("r.p2")
            .and_then(|p| sk.point(p))
            .ok_or("missing corner")?;
        let hole = sk.curve_index("hole").ok_or("missing hole")?;
        assert!((corner - Vec2::new(40.0, 20.0)).len() < 1e-6);
        assert!((sk.radius(hole).ok_or("missing radius")? - 4.0).abs() < 1e-6);
        Ok(())
    }

    #[test]
    fn short_perpendicular_edge_and_tangent_circle_at_translated_datum() -> Result<(), String> {
        let mut session = SketchSession::from_text(
            "line base 900000 900000 900001 900000\nblock base\n\
             point p 900001.03 900000.11\nline edge base.end p\n\
             perpendicular base edge\nlength edge 0.125\n\
             circle hole 900000.4 900000.06 0.04\nradius hole 0.05\n\
             tangent base hole\ndx base.start hole.center 0.4",
        )?;
        let attempt = session.solve();
        assert!(attempt.committed, "{:?}", attempt.report);
        assert_eq!(attempt.dof(), Some(0));
        let sk = session.sketch();
        let p = sk
            .resolve_point("p")
            .and_then(|p| sk.point(p))
            .ok_or("missing point")?;
        let c = sk
            .resolve_point("hole.center")
            .and_then(|p| sk.point(p))
            .ok_or("missing center")?;
        assert!((p - Vec2::new(900001.0, 900000.125)).len() < 1e-6);
        assert!((c - Vec2::new(900000.4, 900000.05)).len() < 1e-6);
        Ok(())
    }

    #[test]
    fn conflicting_dimensions_name_both_source_lines_and_rollback() -> Result<(), String> {
        let mut session = SketchSession::from_text(
            "point a 0 0\npoint b 10 0\nfix a\nfix b\ndistance a b 10\ndistance b a 12",
        )?;
        let before = session.sketch().clone();
        let attempt = session.solve();
        assert!(!attempt.committed);
        assert_eq!(*session.sketch(), before);
        assert_eq!(attempt.dof(), None);
        let message = session.failure_message(&attempt);
        assert!(message.contains("矛盾を確認"), "{message}");
        assert!(
            message.contains("5 行目") && message.contains("6 行目"),
            "{message}"
        );
        Ok(())
    }

    #[test]
    fn underconstrained_and_redundant_are_not_contradictory() -> Result<(), String> {
        let mut session = SketchSession::from_text(
            "point a 0 0\npoint b 10 0\nfix a\ndistance a b 10\ndistance b a 10",
        )?;
        assert!(session.confirmed_dimension_conflicts().is_empty());
        let attempt = session.solve();
        assert!(attempt.committed, "{:?}", attempt.report);
        assert_eq!(attempt.dof(), Some(1));
        assert!(!attempt.report.redundant.is_empty(), "{:?}", attempt.report);
        Ok(())
    }

    #[test]
    fn incompatible_fixed_geometry_is_unresolved_without_direct_certificate() -> Result<(), String>
    {
        let mut session =
            SketchSession::from_text("point a 0 0\npoint b 10 0\nfix a\nfix b\ndistance a b 12")?;
        let attempt = session.solve();
        assert!(!attempt.committed);
        assert!(session.confirmed_dimension_conflicts().is_empty());
        let message = session.failure_message(&attempt);
        assert!(message.contains("未収束"), "{message}");
        assert!(!message.contains("矛盾を確認"), "{message}");
        Ok(())
    }
}
