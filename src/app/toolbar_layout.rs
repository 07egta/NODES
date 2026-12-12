//! Deterministic width-budget plan for the main toolbar (logical egui points).
//! The model intentionally owns no commands, shortcuts, docking or persistence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Add,
    Open,
    Save,
    Export,
    Fit,
    Diagnostics,
    Map,
    Grid,
    Workspace,
    Library,
}
impl Action {
    const ALL: [Self; 10] = [
        Self::Add,
        Self::Open,
        Self::Save,
        Self::Export,
        Self::Fit,
        Self::Diagnostics,
        Self::Map,
        Self::Grid,
        Self::Workspace,
        Self::Library,
    ];
}
pub const GAP: f32 = 4.0;
const ICON_WIDTH: f32 = 28.0;
const MENU_WIDTH: f32 = 64.0;
const OVERFLOW_WIDTH: f32 = 92.0;
const BRAND_WIDTH: f32 = 108.0;
const NAME_WIDTH: f32 = 225.0;
const SAFETY: f32 = 20.0;
#[cfg(test)]
const MIN_STRIP_WIDTH: f32 = MENU_WIDTH + OVERFLOW_WIDTH + GAP + SAFETY;

/// The first actions have higher priority. All actions omitted from the
/// visible strip remain reachable through overflow. At pathological widths,
/// the File menu and overflow are the sole direct controls.
#[derive(Clone, Debug)]
pub struct Plan {
    pub brand: bool,
    pub menus: bool,
    pub name_edit: bool,
    pub overflow: bool,
    visible: [bool; 10],
}
impl Plan {
    pub fn show(&self, action: Action) -> bool {
        self.visible[action as usize]
    }
    #[cfg(test)]
    fn used_width(&self) -> f32 {
        let count = 1
            + usize::from(self.brand)
            + usize::from(self.overflow)
            + if self.menus { 3 } else { 0 }
            + usize::from(self.name_edit)
            + self.visible.iter().filter(|visible| **visible).count();
        (MENU_WIDTH
            + if self.brand { BRAND_WIDTH } else { 0.0 }
            + if self.menus { 3.0 * MENU_WIDTH } else { 0.0 }
            + if self.name_edit { NAME_WIDTH } else { 0.0 }
            + if self.overflow { OVERFLOW_WIDTH } else { 0.0 }
            + self.visible.iter().filter(|visible| **visible).count() as f32 * ICON_WIDTH)
            + count.saturating_sub(1) as f32 * GAP
            + SAFETY
    }
}

pub fn plan(width: f32) -> Plan {
    let width = if width.is_finite() {
        width.max(0.0)
    } else {
        0.0
    };
    let mut result = Plan {
        brand: false,
        menus: false,
        name_edit: false,
        overflow: true,
        visible: [false; 10],
    };
    let capacity = width - MENU_WIDTH - OVERFLOW_WIDTH - GAP - SAFETY;
    // Reserve space for the overflow *before* admitting optional controls.
    let mut remaining = capacity;
    if remaining >= ICON_WIDTH + GAP {
        result.visible[Action::Add as usize] = true;
        remaining -= ICON_WIDTH + GAP;
    }
    if remaining >= ICON_WIDTH + GAP {
        result.visible[Action::Save as usize] = true;
        remaining -= ICON_WIDTH + GAP;
    }
    for action in [
        Action::Open,
        Action::Export,
        Action::Fit,
        Action::Diagnostics,
        Action::Workspace,
        Action::Library,
        Action::Map,
        Action::Grid,
    ] {
        if remaining >= ICON_WIDTH + GAP {
            result.visible[action as usize] = true;
            remaining -= ICON_WIDTH + GAP;
        }
    }
    if remaining >= BRAND_WIDTH + GAP {
        result.brand = true;
        remaining -= BRAND_WIDTH + GAP;
    }
    if remaining >= 3.0 * (MENU_WIDTH + GAP) {
        result.menus = true;
        remaining -= 3.0 * (MENU_WIDTH + GAP);
    }
    if remaining >= NAME_WIDTH + GAP {
        result.name_edit = true;
    }
    // Eliminate overflow only if the full menu and all actions fit without it.
    let all_actions = Action::ALL.iter().all(|action| result.show(*action));
    if all_actions && result.menus {
        // The overflow reservation was already charged. Removing it can only
        // free room, so the full strip remains within the width budget.
        result.overflow = false;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn width_fixtures_preserve_reachability_and_budget() {
        for width in [180.0, 240.0, 320.0, 480.0, 768.0, 900.0, 1100.0, 1600.0] {
            let p = plan(width);
            if width >= MIN_STRIP_WIDTH {
                assert!(p.used_width() <= width + 0.01, "width={width}: {p:?}");
            }
            for action in Action::ALL {
                assert!(
                    p.show(action) || p.overflow,
                    "{action:?} inaccessible at {width}"
                );
            }
            assert!(p.menus || p.overflow);
        }
    }
    #[test]
    fn smallest_widths_preserve_file_and_overflow() {
        for width in [140.0, 180.0, 200.0] {
            let p = plan(width);
            assert!(p.overflow);
            assert!(!p.menus);
        }
    }
    #[test]
    fn priorities_and_monotonicity() {
        let widths = [140.0, 200.0, 320.0, 480.0, 768.0, 900.0, 1200.0, 1600.0];
        for pair in widths.windows(2) {
            let a = plan(pair[0]);
            let b = plan(pair[1]);
            for action in Action::ALL {
                assert!(
                    !a.show(action) || b.show(action),
                    "{action:?} lost when growing"
                );
            }
        }
    }
    #[test]
    fn transition_boundary_fixtures() {
        for width in 180..1800 {
            let p = plan(width as f32);
            assert!(p.used_width() <= width as f32 + 0.01, "width={width}");
            assert!(
                Action::ALL
                    .iter()
                    .all(|action| p.show(*action) || p.overflow)
            );
        }
    }
    #[test]
    fn nonfinite_width_is_safe() {
        for width in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert!(plan(width).overflow);
        }
    }
}
