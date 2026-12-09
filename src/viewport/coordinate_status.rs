//! Read-only coordinate/snap status presentation.
//! This module never calculates geometry, changes a CPlane or adjusts snap settings.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SnapDisplay {
    Disabled,
    Bypassed,
    EnabledNoHit,
    Hit { label: &'static str, approximate: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct CoordinateStatus {
    pub world: Option<[f64; 3]>,
    pub local: Option<[f64; 3]>,
    pub snap: SnapDisplay,
}

impl CoordinateStatus {
    pub(super) fn new(
        world: Option<[f64; 3]>,
        local: Option<[f64; 3]>,
        snap: SnapDisplay,
    ) -> Self {
        let finite = |coords: &[f64; 3]| coords.iter().all(|v| v.is_finite());
        let world = world.filter(finite);
        let local = local.filter(finite).filter(|_| world.is_some());
        Self { world, local, snap }
    }

    pub(super) fn label(self) -> String {
        let mut text = String::from("カーソル W XYZ ");
        match self.world {
            Some(p) => text.push_str(&format!(
                "{}, {}, {} mm",
                number(p[0]),
                number(p[1]),
                number(p[2])
            )),
            None => text.push_str("未確定"),
        }
        text.push_str("  ·  CPlane U,V,H ");
        match self.local {
            Some(p) => text.push_str(&format!(
                "{}, {}, {} mm",
                number(p[0]),
                number(p[1]),
                number(p[2])
            )),
            None => text.push_str("未確定"),
        }
        text.push_str("  ·  スナップ ");
        match self.snap {
            SnapDisplay::Disabled => text.push_str("OFF"),
            SnapDisplay::Bypassed => text.push_str("一時OFF (Ctrl)"),
            SnapDisplay::EnabledNoHit => text.push_str("ON・候補なし"),
            SnapDisplay::Hit { label, approximate } => {
                if approximate {
                    text.push_str("近似 ");
                }
                text.push_str(label);
            }
        }
        text
    }
}

fn number(value: f64) -> String {
    // Same precision convention as the existing CPlane probe.
    if value != 0.0 && value.abs() < 0.001 {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinate_status_unresolved_cursor_never_reuses_old_coordinates() {
        let valid = CoordinateStatus::new(
            Some([12.5, -3.0, 0.0]),
            Some([1.0, 2.0, 0.0]),
            SnapDisplay::Hit { label: "端点", approximate: false },
        );
        assert!(valid.label().contains("12.5, -3, 0 mm"));
        assert!(valid.label().contains("CPlane U,V,H 1, 2, 0 mm"));
        let missing = CoordinateStatus::new(None, Some([1.0, 2.0, 0.0]), SnapDisplay::EnabledNoHit);
        assert!(missing.label().contains("カーソル W XYZ 未確定"));
        assert!(missing.label().contains("CPlane U,V,H 未確定"));
        assert!(!missing.label().contains("12.5"));
    }

    #[test]
    fn coordinate_status_view_change_invalidates_and_refreshes_frame() {
        let top = CoordinateStatus::new(Some([4.0, 5.0, 0.0]), Some([4.0, 5.0, 0.0]), SnapDisplay::EnabledNoHit);
        let front = CoordinateStatus::new(None, None, SnapDisplay::EnabledNoHit);
        let restored = CoordinateStatus::new(Some([4.0, 0.0, 5.0]), Some([4.0, 0.0, 5.0]), SnapDisplay::EnabledNoHit);
        assert_ne!(top.label(), front.label());
        assert_ne!(front.label(), restored.label());
        assert!(front.label().contains("未確定"));
    }

    #[test]
    fn coordinate_status_snap_disabled_bypassed_and_ranked_hit() {
        for (snap, expected) in [
            (SnapDisplay::Disabled, "スナップ OFF"),
            (SnapDisplay::Bypassed, "スナップ 一時OFF (Ctrl)"),
            (SnapDisplay::EnabledNoHit, "スナップ ON・候補なし"),
            (SnapDisplay::Hit { label: "交点", approximate: false }, "スナップ 交点"),
            (SnapDisplay::Hit { label: "面", approximate: true }, "スナップ 近似 面"),
        ] {
            let status = CoordinateStatus::new(Some([0.0; 3]), None, snap);
            assert!(status.label().contains(expected), "{}", status.label());
        }
    }

    #[test]
    fn coordinate_status_rejects_nonfinite_values_and_preserves_small_precision() {
        let status = CoordinateStatus::new(
            Some([1.0e-12, 2.0, 3.0]),
            Some([f64::NAN, 0.0, 0.0]),
            SnapDisplay::Disabled,
        );
        let label = status.label();
        assert!(label.contains("1e-12"));
        assert!(label.contains("CPlane U,V,H 未確定"));
        let invalid = CoordinateStatus::new(
            Some([f64::INFINITY, 0.0, 0.0]),
            Some([1.0, 2.0, 3.0]),
            SnapDisplay::Disabled,
        );
        assert!(invalid.world.is_none());
        assert!(invalid.local.is_none());
        assert!(!invalid.label().contains("inf"));
    }
}
