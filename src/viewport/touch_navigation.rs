//! Native two-contact viewport navigation. No renderer, geometry or hit-test state.

use eframe::egui::{Pos2, Rect, Vec2};

#[derive(Clone, Copy)]
pub(super) struct TouchSample {
    pub started_at: f64,
    pub start: Pos2,
    pub center: Pos2,
    pub translation: Vec2,
    pub zoom: f32,
    pub fingers: usize,
}

pub(super) struct TouchFrame {
    pub now: f64,
    pub focused: bool,
    pub enabled: bool,
    pub can_start: bool,
    pub any_touches: bool,
    pub primary_down: bool,
    pub coalesced: bool,
    pub sample: Option<TouchSample>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TouchMotion {
    pub anchor: Pos2,
    pub pan: Vec2,
    pub zoom: f64,
}

#[derive(Default)]
pub(super) struct TouchOutcome {
    pub block_pointer: bool,
    pub motion: Option<TouchMotion>,
}

struct Capture {
    started_at: f64,
    last_time: f64,
    rect: Rect,
    owned: bool,
}

#[derive(Default)]
pub(super) struct TouchNavigation {
    capture: Option<Capture>,
    // Suppress emulated single-finger events until all contacts and the
    // emulated primary button are up, including the final release frame.
    suppress_pointer: bool,
    // A repeated UI pass must not reinterpret the same final release as a click.
    last_blocked_time: Option<f64>,
}

impl TouchNavigation {
    pub fn cancel(&mut self) {
        if let Some(capture) = &mut self.capture {
            capture.owned = false;
        }
    }

    pub fn step(&mut self, rect: Rect, frame: TouchFrame) -> TouchOutcome {
        let previously_suppressed = self.suppress_pointer;
        if let Some(sample) = frame.sample {
            self.suppress_pointer = true;
            self.last_blocked_time = Some(frame.now);
            let mut outcome = TouchOutcome {
                block_pointer: true,
                motion: None,
            };
            if self
                .capture
                .as_ref()
                .is_none_or(|capture| capture.started_at != sample.started_at)
            {
                // Never adopt an already-running gesture from another pane.
                // Do not reacquire a two->one->two contact sequence.
                self.capture = Some(Capture {
                    started_at: sample.started_at,
                    last_time: frame.now,
                    rect,
                    owned: !previously_suppressed
                        && frame.now.is_finite()
                        && sample.started_at == frame.now
                        && frame.focused
                        && frame.enabled
                        && frame.can_start
                        && sample.fingers == 2
                        && rect.contains(sample.start)
                        && rect.contains(sample.center),
                });
                return outcome;
            }
            let capture = self.capture.as_mut().unwrap();
            capture.owned &=
                frame.focused && frame.enabled && sample.fingers == 2 && capture.rect == rect;
            // egui may run multiple UI passes for the same input time.
            if !capture.owned || !frame.now.is_finite() || frame.now <= capture.last_time {
                return outcome;
            }
            capture.last_time = frame.now;

            let anchor = sample.center - sample.translation;
            let limit = rect.width().max(rect.height()) * 2.0;
            if anchor.x.is_finite()
                && anchor.y.is_finite()
                && sample.center.x.is_finite()
                && sample.center.y.is_finite()
                && sample.translation.x.abs() <= limit
                && sample.translation.y.abs() <= limit
                && (0.125..=8.0).contains(&sample.zoom)
            {
                outcome.motion = Some(TouchMotion {
                    anchor,
                    pan: sample.translation,
                    zoom: f64::from(sample.zoom),
                });
            }
            outcome
        } else {
            self.capture = None;
            let block_pointer = previously_suppressed
                || frame.coalesced
                || self.last_blocked_time == Some(frame.now);
            self.suppress_pointer = block_pointer && (frame.any_touches || frame.primary_down);
            if block_pointer {
                self.last_blocked_time = Some(frame.now);
            }
            TouchOutcome {
                block_pointer,
                motion: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect::from_min_max(Pos2::ZERO, Pos2::new(800.0, 600.0))
    }

    fn sample() -> TouchSample {
        TouchSample {
            started_at: 1.0,
            start: Pos2::new(300.0, 300.0),
            center: Pos2::new(320.0, 300.0),
            translation: Vec2::ZERO,
            zoom: 1.0,
            fingers: 2,
        }
    }

    fn frame(now: f64, sample: Option<TouchSample>) -> TouchFrame {
        TouchFrame {
            now,
            focused: true,
            enabled: true,
            can_start: true,
            any_touches: sample.is_some(),
            primary_down: sample.is_some(),
            coalesced: false,
            sample,
        }
    }

    #[test]
    fn pinch_and_translation_share_the_previous_center_and_apply_once() {
        let mut nav = TouchNavigation::default();
        let area = rect();
        let first = nav.step(area, frame(1.0, Some(sample())));
        assert!(first.block_pointer);
        assert!(first.motion.is_none());
        let next = TouchSample {
            center: Pos2::new(335.0, 292.0),
            translation: Vec2::new(15.0, -8.0),
            zoom: 1.5,
            ..sample()
        };
        let outcome = nav.step(area, frame(2.0, Some(next)));
        assert_eq!(
            outcome.motion,
            Some(TouchMotion {
                anchor: sample().center,
                pan: Vec2::new(15.0, -8.0),
                zoom: 1.5,
            })
        );
        assert!(nav.step(area, frame(2.0, Some(next))).motion.is_none());
    }

    #[test]
    fn outside_or_already_running_gesture_is_not_adopted() {
        let area = rect();
        for (now, first) in [
            (
                1.0,
                TouchSample {
                    start: Pos2::new(-1.0, 20.0),
                    ..sample()
                },
            ),
            (
                1.0,
                TouchSample {
                    center: Pos2::new(801.0, 300.0),
                    ..sample()
                },
            ),
            (2.0, sample()),
        ] {
            let mut nav = TouchNavigation::default();
            assert!(nav.step(area, frame(now, Some(first))).block_pointer);
            let result = nav.step(area, frame(3.0, Some(sample())));
            assert!(result.block_pointer);
            assert!(result.motion.is_none());
        }
    }

    #[test]
    fn release_and_recontact_do_not_leak_emulated_clicks() {
        let mut nav = TouchNavigation::default();
        let area = rect();
        nav.step(area, frame(1.0, Some(sample())));
        let mut one = frame(2.0, None);
        one.any_touches = true;
        one.primary_down = true;
        assert!(nav.step(area, one).block_pointer);
        let again = TouchSample {
            started_at: 3.0,
            ..sample()
        };
        nav.step(area, frame(3.0, Some(again)));
        assert!(nav.step(area, frame(4.0, Some(again))).motion.is_none());
        let mut late_release = frame(5.0, None);
        late_release.primary_down = true;
        assert!(nav.step(area, late_release).block_pointer);
        assert!(nav.step(area, frame(6.0, None)).block_pointer);
        assert!(nav.step(area, frame(6.0, None)).block_pointer);
        assert!(!nav.step(area, frame(7.0, None)).block_pointer);
        let mut coalesced = frame(8.0, None);
        coalesced.coalesced = true;
        assert!(nav.step(area, coalesced).block_pointer);
        assert!(nav.step(area, frame(8.0, None)).block_pointer);
        assert!(!nav.step(area, frame(9.0, None)).block_pointer);
    }

    #[test]
    fn focus_loss_resize_and_extra_contact_cancel_until_all_lift() {
        let area = rect();
        for reason in 0..4 {
            let mut nav = TouchNavigation::default();
            nav.step(area, frame(1.0, Some(sample())));
            let mut invalid = frame(2.0, Some(sample()));
            let mut changed_area = area;
            match reason {
                0 => invalid.focused = false,
                1 => changed_area = area.shrink(5.0),
                2 => invalid.sample.as_mut().unwrap().fingers = 3,
                _ => invalid.enabled = false,
            }
            assert!(nav.step(changed_area, invalid).motion.is_none());
            let result = nav.step(area, frame(3.0, Some(sample())));
            assert!(result.block_pointer);
            assert!(result.motion.is_none());
            assert!(nav.step(area, frame(4.0, None)).block_pointer);
        }
    }

    #[test]
    fn invalid_motion_is_ignored_without_poisoning_the_camera() {
        let area = rect();
        let mut nav = TouchNavigation::default();
        nav.step(area, frame(1.0, Some(sample())));
        for (index, invalid) in [
            TouchSample {
                zoom: f32::NAN,
                ..sample()
            },
            TouchSample {
                zoom: 0.0,
                ..sample()
            },
            TouchSample {
                zoom: 100.0,
                ..sample()
            },
            TouchSample {
                translation: Vec2::new(f32::INFINITY, 0.0),
                ..sample()
            },
            TouchSample {
                center: Pos2::new(f32::NAN, 0.0),
                ..sample()
            },
        ]
        .into_iter()
        .enumerate()
        {
            assert!(
                nav.step(area, frame(2.0 + index as f64, Some(invalid)))
                    .motion
                    .is_none()
            );
        }
        assert!(nav.step(area, frame(10.0, Some(sample()))).motion.is_some());
    }

    fn touch(id: u64, phase: eframe::egui::TouchPhase, pos: Pos2) -> eframe::egui::Event {
        use eframe::egui;
        egui::Event::Touch {
            device_id: egui::TouchDeviceId(1),
            id: egui::TouchId(id),
            phase,
            pos,
            force: None,
        }
    }

    #[test]
    fn native_two_finger_input_reaches_viewport_without_orbit_or_selection() {
        use super::super::{PreviewItem, Viewport};
        use eframe::egui::{self, Event, Modifiers, PointerButton, TouchPhase};
        use nodes::model::{Tree, Value};

        let ctx = egui::Context::default();
        let mut view = Viewport {
            first_fit: false,
            span: 220.0,
            ..Default::default()
        };
        let items = [PreviewItem {
            node_id: 1,
            tree: Tree::single(Value::Point([0.0, 0.0, 0.0])),
            selected: false,
        }];
        let run = |view: &mut Viewport, time: f64, events: Vec<Event>| {
            let mut picked = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect()),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        picked = view.show(ui, &items);
                    });
                },
            );
            picked
        };
        run(&mut view, 0.1, vec![]);
        let p = view.test_project([0.0, 0.0, 0.0]).unwrap();
        let q = p + Vec2::new(40.0, 0.0);
        run(&mut view, 0.2, vec![Event::PointerMoved(p)]);
        run(
            &mut view,
            0.3,
            vec![
                touch(1, TouchPhase::Start, p),
                Event::PointerButton {
                    pos: p,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        run(&mut view, 0.4, vec![touch(2, TouchPhase::Start, q)]);
        let (yaw, pitch, target, span) = (view.yaw, view.pitch, view.target, view.span);
        let p2 = p + Vec2::new(-20.0, 16.0);
        let q2 = q + Vec2::new(20.0, 16.0);
        assert_eq!(
            run(
                &mut view,
                0.5,
                vec![
                    touch(1, TouchPhase::Move, p2),
                    touch(2, TouchPhase::Move, q2),
                    Event::PointerMoved(p2),
                ],
            ),
            None
        );
        assert!((view.span - span / 2.0).abs() < 1.0e-6);
        assert_ne!(view.target, target);
        assert_eq!((view.yaw, view.pitch), (yaw, pitch));
        run(&mut view, 0.6, vec![touch(2, TouchPhase::End, q2)]);
        assert_eq!(
            run(
                &mut view,
                0.7,
                vec![
                    touch(1, TouchPhase::End, p2),
                    Event::PointerButton {
                        pos: p2,
                        button: PointerButton::Primary,
                        pressed: false,
                        modifiers: Modifiers::NONE,
                    },
                    Event::PointerGone,
                ],
            ),
            None
        );
        assert!(view.take_box_selection().is_none());
        assert_eq!((view.yaw, view.pitch), (yaw, pitch));
    }
}
