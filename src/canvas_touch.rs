//! Canvas-local guard for touch / pen cancellation. No OS or gesture changes.
use eframe::egui::{Event, TouchDeviceId, TouchId, TouchPhase};

#[derive(Default)]
pub(crate) struct TouchGate {
    active: Vec<(TouchDeviceId, TouchId)>,
    suppressed: bool,
}

impl TouchGate {
    /// Reject pointer side effects until all interrupted contacts are released.
    pub(crate) fn observe(&mut self, events: &[Event], focused: bool, pointer_down: bool) -> bool {
        let mut interrupted = false;
        let mut saw_touch = false;
        for event in events {
            match event {
                Event::Touch {
                    device_id,
                    id,
                    phase,
                    ..
                } => {
                    saw_touch = true;
                    let key = (*device_id, *id);
                    match phase {
                        TouchPhase::Start => {
                            if !self.active.contains(&key) {
                                self.active.push(key);
                            }
                            if self.active.len() > 1 {
                                self.suppressed = true;
                                interrupted = true;
                            }
                        }
                        TouchPhase::Move => {}
                        TouchPhase::End => {
                            self.active.retain(|contact| *contact != key);
                        }
                        TouchPhase::Cancel => {
                            self.active.clear();
                            self.suppressed = true;
                            interrupted = true;
                        }
                    }
                }
                Event::PointerGone | Event::WindowFocused(false) if !self.active.is_empty() => {
                    self.active.clear();
                    self.suppressed = true;
                    interrupted = true;
                }
                _ => {}
            }
        }
        if !focused && !self.active.is_empty() {
            self.active.clear();
            self.suppressed = true;
            interrupted = true;
        }
        // Never re-arm on the same frame as the final Touch::End/cancel.
        // Consume an additional clean mouse frame before accepting input.
        if self.suppressed && self.active.is_empty() && !pointer_down && !interrupted && !saw_touch
        {
            self.suppressed = false;
            return true;
        }
        self.suppressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    fn touch(id: u64, phase: TouchPhase) -> Event {
        Event::Touch {
            device_id: TouchDeviceId(7),
            id: TouchId(id),
            phase,
            pos: egui::pos2(45.0, 90.0),
            force: None,
        }
    }

    #[test]
    fn mouse_input_unchanged() {
        let mut gate = TouchGate::default();
        assert!(!gate.observe(&[], true, true));
        assert!(!gate.observe(&[], true, false));
    }

    #[test]
    fn tap_and_drag_are_allowed() {
        let mut gate = TouchGate::default();
        assert!(!gate.observe(&[touch(1, TouchPhase::Start)], true, true));
        assert!(!gate.observe(&[touch(1, TouchPhase::Move)], true, true));
        assert!(!gate.observe(&[touch(1, TouchPhase::End)], true, false));
    }

    #[test]
    fn long_press_remains_backend_owned() {
        let mut gate = TouchGate::default();
        assert!(!gate.observe(&[touch(5, TouchPhase::Start)], true, true));
        assert!(!gate.observe(&[], true, true));
        assert!(!gate.observe(&[], true, true));
        assert!(!gate.observe(&[touch(5, TouchPhase::End)], true, false));
    }

    #[test]
    fn second_contact_blocks_release_then_mouse_recovers() {
        let mut gate = TouchGate::default();
        assert!(!gate.observe(&[touch(1, TouchPhase::Start)], true, true));
        assert!(gate.observe(&[touch(2, TouchPhase::Start)], true, true));
        assert!(gate.observe(&[touch(1, TouchPhase::End)], true, true));
        assert!(gate.observe(&[touch(2, TouchPhase::End)], true, false));
        assert!(gate.observe(&[], true, false));
        assert!(!gate.observe(&[], true, true));
    }

    #[test]
    fn cancel_blocks_synthetic_click() {
        let mut gate = TouchGate::default();
        assert!(!gate.observe(&[touch(1, TouchPhase::Start)], true, true));
        assert!(gate.observe(&[touch(1, TouchPhase::Cancel)], true, false));
        assert!(gate.observe(&[], true, false));
        assert!(!gate.observe(&[touch(2, TouchPhase::Start)], true, true));
    }

    #[test]
    fn focus_loss_and_pointer_gone_interrupt() {
        let mut gate = TouchGate::default();
        assert!(!gate.observe(&[touch(1, TouchPhase::Start)], true, true));
        assert!(gate.observe(&[Event::WindowFocused(false)], false, false));
        assert!(gate.observe(&[], true, false));
        assert!(!gate.observe(&[touch(2, TouchPhase::Start)], true, true));
        assert!(gate.observe(&[Event::PointerGone], true, false));
    }

    #[test]
    fn duplicate_start_does_not_count_as_multitouch() {
        let mut gate = TouchGate::default();
        assert!(!gate.observe(&[touch(1, TouchPhase::Start)], true, true));
        assert!(!gate.observe(&[touch(1, TouchPhase::Start)], true, true));
        assert!(!gate.observe(&[touch(1, TouchPhase::End)], true, false));
    }
}
