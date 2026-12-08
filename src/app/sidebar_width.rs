//! Sidebar layout bounds in egui points (DPI-independent logical units).
//! Keep this independent of docking, project persistence and canvas transforms.

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SidebarBounds {
    pub min: f32,
    pub max: f32,
    pub initial: f32,
}

impl SidebarBounds {
    fn new(available: f32, minimum: f32, preferred: f32, fraction: f32, cap: f32) -> Self {
        let available = if available.is_finite() {
            available.max(0.0)
        } else {
            0.0
        };
        // Never advertise a minimum larger than the physical space left for
        // the panel. Keep a small center area even on a compact viewport.
        let max = (available - CANVAS_RESERVE).max(0.0).min(cap);
        let min = minimum.min(max);
        let initial = (available * fraction).min(preferred).clamp(min, max);
        Self { min, max, initial }
    }

    pub(super) fn range(self) -> std::ops::RangeInclusive<f32> {
        self.min..=self.max
    }
}

const CANVAS_RESERVE: f32 = 120.0;

pub(super) fn library(remaining: f32) -> SidebarBounds {
    SidebarBounds::new(remaining, 140.0, 205.0, 0.33, 290.0)
}

pub(super) fn workspace(remaining: f32) -> SidebarBounds {
    SidebarBounds::new(remaining, 150.0, 850.0, 0.42, 850.0)
}

/// Retain the pre-shrink user drag preference while egui clamps a panel.
/// A constrained-width panel is not an intentional user resize.
#[derive(Default)]
pub(super) struct SidebarWidths {
    library: Option<f32>,
    workspace: Option<f32>,
    last_library_bounds: Option<SidebarBounds>,
    last_workspace_bounds: Option<SidebarBounds>,
}

impl SidebarWidths {
    pub(super) fn prepare(
        &mut self,
        ctx: &egui::Context,
        name: &'static str,
        bounds: SidebarBounds,
    ) {
        let (stored, previous_bounds) = if name == "library" {
            (&mut self.library, &mut self.last_library_bounds)
        } else {
            (&mut self.workspace, &mut self.last_workspace_bounds)
        };
        let id = egui::Id::new(name);
        if let Some(mut state) = egui::containers::panel::PanelState::load(ctx, id) {
            let observed = state.size().x;
            // Only accept widths recorded during an unconstrained previous
            // frame. If a resize happened while screen width was restricted,
            // preserve the last known user preference.
            if let Some(old) = *previous_bounds
                && observed.is_finite()
                && old.max >= old.min
                && old.max > old.min
                && observed >= old.min
                && observed <= old.max
                && !stored.is_some_and(|saved| saved > old.max)
            {
                *stored = Some(observed);
            }
            if let Some(preference) = *stored
                && preference.is_finite()
                && preference >= bounds.min
                && preference <= bounds.max
                && (observed - preference).abs() > 0.5
            {
                if name == "library" {
                    state.rect.max.x = state.rect.min.x + preference;
                } else {
                    state.rect.min.x = state.rect.max.x - preference;
                }
                ctx.data_mut(|data| data.insert_persisted(id, state));
            }
        }
        *previous_bounds = Some(bounds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_keep_canvas_space_and_never_invert() {
        for available in [0., 30., 110., 120., 180., 300., 850., 1600., f32::NAN] {
            for bounds in [library(available), workspace(available)] {
                assert!(bounds.min >= 0.);
                assert!(bounds.max >= bounds.min);
                assert!(bounds.max <= (available - CANVAS_RESERVE).max(0.).min(850.)
                    || !available.is_finite());
                assert!((bounds.min..=bounds.max).contains(&bounds.initial));
            }
        }
    }
}
