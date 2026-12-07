//! Session-local animation transport. Clock readings are injected only into
//! evaluation snapshots; node mathematics, the project and its undo history stay pure.
use crate::engine::Evaluation;
use crate::model::{Graph, Node, NodeKind};
use std::time::{Duration, Instant};

pub const MAX_FRAME: u32 = 1_000_000_000;
pub const MAX_FPS: u32 = 240;
pub const MAX_OFFLINE_FRAMES: u32 = 10_000;
/// Limit automatic submissions even on fast graphs (issue #402).
pub const MIN_AUTO_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameRange {
    start: u32,
    end: u32,
    fps: u32,
}

impl FrameRange {
    /// Both endpoints are included. Integer FPS keeps frame indexing exact.
    pub fn new(start: u32, end: u32, fps: u32) -> Result<Self, String> {
        if start > end || end > MAX_FRAME || !(1..=MAX_FPS).contains(&fps) {
            return Err("フレーム範囲または FPS が範囲外です。".into());
        }
        Ok(Self { start, end, fps })
    }

    pub fn start(self) -> u32 {
        self.start
    }

    pub fn end(self) -> u32 {
        self.end
    }

    pub fn fps(self) -> u32 {
        self.fps
    }

    fn contains(self, frame: u32) -> bool {
        (self.start..=self.end).contains(&frame)
    }

    fn count(self) -> u32 {
        self.end - self.start + 1
    }

    fn seconds(self, frame: u32) -> f64 {
        f64::from(frame) / f64::from(self.fps)
    }
}

impl Default for FrameRange {
    fn default() -> Self {
        Self {
            start: 0,
            end: 299,
            fps: 30,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlaybackMode {
    /// Sample the monotonic clock; skip obsolete frames rather than catch up.
    #[default]
    RealTime,
    /// Advance one frame only when the previous evaluation has completed.
    FixedStep,
}

#[derive(Clone, Debug, Default)]
pub struct Timeline {
    range: FrameRange,
    mode: PlaybackMode,
    looping: bool,
    /// None leaves the manually entered node values untouched.
    frame: Option<u32>,
    /// Wall time and frame at play/resume. Never consulted by the evaluator.
    anchor: Option<(Instant, u32)>,
}

impl Timeline {
    pub fn range(&self) -> FrameRange {
        self.range
    }

    pub fn mode(&self) -> PlaybackMode {
        self.mode
    }

    pub fn looping(&self) -> bool {
        self.looping
    }

    pub fn frame(&self) -> Option<u32> {
        self.frame
    }

    pub fn playing(&self) -> bool {
        self.anchor.is_some()
    }

    /// Change settings atomically and pause before changing the time mapping.
    pub fn configure(&mut self, range: FrameRange, mode: PlaybackMode, looping: bool) {
        self.pause();
        self.range = range;
        self.mode = mode;
        self.looping = looping;
        if let Some(frame) = self.frame {
            self.frame = Some(frame.clamp(range.start, range.end));
        }
    }

    /// Idempotent: repeated Play cannot start a second clock.
    pub fn play(&mut self, now: Instant) {
        if self.playing() {
            return;
        }
        let frame = match self.frame {
            Some(frame) if frame != self.range.end || self.looping => frame,
            _ => self.range.start,
        };
        self.frame = Some(frame);
        if self.range.start != self.range.end {
            self.anchor = Some((now, frame));
        }
    }

    /// Freeze the last requested frame, not an unsubmitted wall-clock sample.
    pub fn pause(&mut self) {
        self.anchor = None;
    }

    /// Stop and rewind to the inclusive start frame.
    pub fn stop(&mut self) {
        self.pause();
        self.frame = Some(self.range.start);
    }

    /// Return to the project's saved inputs without writing any values back.
    pub fn manual(&mut self) {
        self.pause();
        self.frame = None;
    }

    pub fn seek(&mut self, frame: u32) -> Result<(), String> {
        if !self.range.contains(frame) {
            return Err("フレーム番号が再生範囲外です。".into());
        }
        self.pause();
        self.frame = Some(frame);
        Ok(())
    }

    /// Honor the nominal FPS when it is slower than the safety limit.
    pub fn auto_interval(&self) -> Duration {
        let frame_nanos = 1_000_000_000_u64.div_ceil(u64::from(self.range.fps));
        MIN_AUTO_INTERVAL.max(Duration::from_nanos(frame_nanos))
    }

    /// The caller passes idle only after its existing worker has adopted the
    /// previous result and has neither pending nor in-flight work.
    pub fn auto_wait(&self, idle: bool, since_submit: Duration) -> Option<Duration> {
        (self.playing() && idle).then(|| self.auto_interval().saturating_sub(since_submit))
    }

    /// Called at most once per idle submission opportunity, never in a
    /// catch-up loop. Returns whether a new graph snapshot is needed.
    pub fn advance(&mut self, now: Instant) -> bool {
        let Some((anchor, origin)) = self.anchor else {
            return false;
        };
        let Some(previous) = self.frame else {
            return false;
        };
        let index = match self.mode {
            PlaybackMode::RealTime => {
                u128::from(origin - self.range.start)
                    + now.saturating_duration_since(anchor).as_nanos() * u128::from(self.range.fps)
                        / 1_000_000_000
            }
            PlaybackMode::FixedStep => u128::from(previous - self.range.start) + 1,
        };
        let count = u128::from(self.range.count());
        let offset = if self.looping {
            index % count
        } else {
            if index >= count - 1 {
                self.pause();
            }
            index.min(count - 1)
        };
        // offset is strictly smaller than the validated frame count.
        let frame = self.range.start + offset as u32;
        self.frame = Some(frame);
        frame != previous
    }

    pub fn snapshot(&self, graph: &Graph) -> Graph {
        let mut snapshot = graph.clone();
        if let Some(frame) = self.frame {
            apply_frame(&mut snapshot, self.range, frame);
        }
        snapshot
    }
}

fn input_is_free(node: &Node, key: &str) -> bool {
    !node.off && node.baked.is_none() && !node.inputs.contains_key(key)
}

fn time_key(node: &Node) -> Option<&'static str> {
    match node.kind {
        NodeKind::Timer => Some("elapsed"),
        NodeKind::FrameTime | NodeKind::FramePulse => Some("frame"),
        NodeKind::AnimationKeyframe => Some("time"),
        _ => None,
    }
}

/// A wired Timer run flag is conservatively treated as potentially enabled.
/// Disabled, frozen and externally time-driven nodes never trigger playback.
pub fn has_live_targets(graph: &Graph) -> bool {
    graph.nodes.iter().any(|node| {
        time_key(node).is_some_and(|key| input_is_free(node, key))
            && (node.kind != NodeKind::Timer
                || node.inputs.contains_key("run")
                || node
                    .params
                    .get("run")
                    .is_some_and(|run| run.is_finite() && *run != 0.))
    })
}

fn apply_frame(graph: &mut Graph, range: FrameRange, frame: u32) {
    for node in &mut graph.nodes {
        let Some(key) = time_key(node) else {
            continue;
        };
        if !input_is_free(node, key) {
            continue;
        }
        let value = match node.kind {
            NodeKind::FrameTime | NodeKind::FramePulse => f64::from(frame),
            _ => range.seconds(frame),
        };
        node.params.insert(key.into(), value);
        if node.kind == NodeKind::FrameTime && input_is_free(node, "fps") {
            node.params.insert("fps".into(), f64::from(range.fps));
        }
    }
}

/// Explicit, reproducible frame snapshot. No wall time or persistent mutation.
pub fn frame_snapshot(graph: &Graph, range: FrameRange, frame: u32) -> Result<Graph, String> {
    if !range.contains(frame) {
        return Err("フレーム番号が再生範囲外です。".into());
    }
    let mut snapshot = graph.clone();
    apply_frame(&mut snapshot, range, frame);
    Ok(snapshot)
}

/// Offline evaluation uses the existing capability-restricted graph API.
/// One requested frame yields one result; cancellation never returns a partial frame.
pub fn evaluate_frame(
    graph: &Graph,
    range: FrameRange,
    frame: u32,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<Evaluation, String> {
    if cancel() {
        return Err("フレーム評価を中断しました。".into());
    }
    let snapshot = frame_snapshot(graph, range, frame)?;
    let result = crate::graph_api::evaluate(&snapshot, cancel)?;
    if result.cancelled || cancel() {
        return Err("フレーム評価を中断しました。".into());
    }
    Ok(result)
}

/// Bounded, sequential offline evaluation. Results are streamed to the caller,
/// not accumulated; callers decide whether and how to store/render them.
pub fn evaluate_range(
    graph: &Graph,
    range: FrameRange,
    cancel: &(dyn Fn() -> bool + Sync),
    mut consume: impl FnMut(u32, Evaluation) -> Result<(), String>,
) -> Result<(), String> {
    if range.count() > MAX_OFFLINE_FRAMES {
        return Err("一度に評価できるフレーム数を超えています。".into());
    }
    for frame in range.start..=range.end {
        consume(frame, evaluate_frame(graph, range, frame, cancel)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Tree, Value};

    fn range(start: u32, end: u32, fps: u32) -> FrameRange {
        FrameRange::new(start, end, fps).unwrap()
    }

    fn playback(mode: PlaybackMode, looping: bool) -> Timeline {
        let mut timeline = Timeline::default();
        timeline.configure(range(10, 20, 10), mode, looping);
        timeline
    }

    #[test]
    fn real_time_samples_monotonic_anchor_without_accumulated_error() {
        let t = Instant::now();
        let mut timeline = playback(PlaybackMode::RealTime, true);
        timeline.play(t);
        timeline.play(t + Duration::from_millis(50));
        assert!(!timeline.advance(t + Duration::from_millis(99)));
        assert!(timeline.advance(t + Duration::from_millis(100)));
        assert_eq!(timeline.frame(), Some(11));
        assert!(timeline.advance(t + Duration::from_millis(1_050)));
        assert_eq!(timeline.frame(), Some(20));
        assert!(timeline.advance(t + Duration::from_millis(1_100)));
        assert_eq!(timeline.frame(), Some(10));
        assert!(timeline.advance(t + Duration::from_secs(1_000)));
        assert_eq!(timeline.frame(), Some(11));
    }

    #[test]
    fn fixed_step_never_catches_up_and_stops_at_end() {
        let t = Instant::now();
        let mut timeline = playback(PlaybackMode::FixedStep, false);
        timeline.play(t);
        assert!(timeline.advance(t + Duration::from_secs(60)));
        assert_eq!(timeline.frame(), Some(11));
        for frame in 12..=20 {
            assert!(timeline.advance(t + Duration::from_secs(120)));
            assert_eq!(timeline.frame(), Some(frame));
        }
        assert!(!timeline.playing());
        assert!(!timeline.advance(t + Duration::from_secs(500)));
        timeline.play(t);
        assert_eq!(timeline.frame(), Some(10));
    }

    #[test]
    fn pause_resume_seek_stop_and_manual_are_distinct() {
        let t = Instant::now();
        let mut timeline = playback(PlaybackMode::RealTime, false);
        timeline.play(t);
        timeline.advance(t + Duration::from_millis(300));
        timeline.pause();
        assert!(!timeline.advance(t + Duration::from_secs(10)));
        assert_eq!(timeline.frame(), Some(13));
        timeline.play(t + Duration::from_secs(20));
        timeline.advance(t + Duration::from_millis(20_200));
        assert_eq!(timeline.frame(), Some(15));
        assert!(timeline.seek(21).is_err());
        assert_eq!(timeline.frame(), Some(15));
        timeline.seek(18).unwrap();
        assert!(!timeline.playing());
        assert_eq!(timeline.frame(), Some(18));
        timeline.stop();
        assert_eq!(timeline.frame(), Some(10));
        timeline.manual();
        assert_eq!(timeline.frame(), None);
    }

    #[test]
    fn automatic_work_has_no_queue_or_unbounded_catch_up() {
        let t = Instant::now();
        let mut timeline = playback(PlaybackMode::FixedStep, true);
        assert_eq!(timeline.auto_wait(true, Duration::MAX), None);
        timeline.play(t);
        for _ in 0..100 {
            assert_eq!(timeline.auto_wait(false, Duration::MAX), None);
        }
        assert_eq!(timeline.frame(), Some(10));
        assert_eq!(
            timeline.auto_wait(true, Duration::from_millis(99)),
            Some(Duration::from_millis(1))
        );
        assert_eq!(
            timeline.auto_wait(true, Duration::MAX),
            Some(Duration::ZERO)
        );
        timeline.advance(t + Duration::from_secs(100));
        assert_eq!(timeline.frame(), Some(11));
        timeline.seek(20).unwrap();
        timeline.play(t);
        timeline.advance(t);
        assert_eq!(timeline.frame(), Some(10));
        timeline.configure(range(20, 20, 10), PlaybackMode::FixedStep, true);
        timeline.play(t);
        assert!(!timeline.playing());
        assert_eq!(timeline.auto_wait(true, Duration::MAX), None);
    }

    #[test]
    fn low_fps_never_runs_faster_than_the_requested_cadence() {
        let t = Instant::now();
        for mode in [PlaybackMode::RealTime, PlaybackMode::FixedStep] {
            let mut timeline = Timeline::default();
            timeline.configure(range(0, 5, 1), mode, false);
            timeline.play(t);
            assert_eq!(timeline.auto_interval(), Duration::from_secs(1));
            assert_eq!(
                timeline.auto_wait(true, Duration::from_millis(100)),
                Some(Duration::from_millis(900))
            );
            assert_eq!(
                timeline.auto_wait(true, Duration::from_secs(1)),
                Some(Duration::ZERO)
            );
            assert!(timeline.advance(t + Duration::from_secs(1)));
            assert_eq!(timeline.frame(), Some(1));
        }
    }

    #[test]
    fn range_validation_and_extreme_frames() {
        assert!(FrameRange::new(5, 4, 30).is_err());
        assert!(FrameRange::new(0, MAX_FRAME + 1, 30).is_err());
        assert!(FrameRange::new(0, 1, 0).is_err());
        assert!(FrameRange::new(0, 1, MAX_FPS + 1).is_err());
        let r = range(MAX_FRAME - 1, MAX_FRAME, 1);
        assert_eq!(r.seconds(MAX_FRAME), 1e9);
        let mut timeline = Timeline::default();
        timeline.configure(r, PlaybackMode::RealTime, false);
        let t = Instant::now();
        timeline.play(t);
        timeline.advance(t + Duration::from_secs(100));
        assert_eq!(timeline.frame(), Some(MAX_FRAME));
        assert!(!timeline.playing());
    }

    #[test]
    fn snapshot_preserves_wires_disabled_nodes_and_document() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let timer = graph.add(NodeKind::Timer, [0., 0.]).unwrap();
        let wired = graph.add(NodeKind::Timer, [0., 0.]).unwrap();
        let disabled = graph.add(NodeKind::Timer, [0., 0.]).unwrap();
        graph.connect(source, wired, "elapsed").unwrap();
        graph.node_mut(disabled).unwrap().off = true;
        assert!(!has_live_targets(&graph));
        graph
            .node_mut(timer)
            .unwrap()
            .params
            .insert("run".into(), 1.);
        assert!(has_live_targets(&graph));
        let frame_time = graph.add(NodeKind::FrameTime, [0., 0.]).unwrap();
        let keyframe = graph.add(NodeKind::AnimationKeyframe, [0., 0.]).unwrap();
        let original = graph.clone();
        let snapshot = frame_snapshot(&graph, range(0, 90, 30), 90).unwrap();
        assert_eq!(snapshot.node(timer).unwrap().params["elapsed"], 3.);
        assert_eq!(snapshot.node(frame_time).unwrap().params["frame"], 90.);
        assert_eq!(snapshot.node(frame_time).unwrap().params["fps"], 30.);
        assert_eq!(snapshot.node(keyframe).unwrap().params["time"], 3.);
        assert_eq!(snapshot.node(wired), graph.node(wired));
        assert_eq!(snapshot.node(disabled), graph.node(disabled));
        assert_eq!(graph, original);
        assert_eq!(Timeline::default().snapshot(&graph), original);
    }

    #[test]
    fn baked_and_wired_frame_inputs_are_never_overwritten() {
        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let frame_time = graph.add(NodeKind::FrameTime, [0., 0.]).unwrap();
        let pulse = graph.add(NodeKind::FramePulse, [0., 0.]).unwrap();
        graph.connect(source, frame_time, "fps").unwrap();
        graph
            .bake_node(pulse, &Tree::single(Value::Number(1.)))
            .unwrap();
        let snapshot = frame_snapshot(&graph, range(0, 60, 60), 30).unwrap();
        let time = snapshot.node(frame_time).unwrap();
        assert_eq!(time.params["frame"], 30.);
        assert_eq!(
            time.params.get("fps"),
            graph.node(frame_time).unwrap().params.get("fps")
        );
        assert_eq!(time.inputs["fps"], source);
        assert_eq!(snapshot.node(pulse), graph.node(pulse));
        graph.connect(source, frame_time, "frame").unwrap();
        assert!(!has_live_targets(&graph));
        assert_eq!(frame_snapshot(&graph, range(0, 60, 60), 30).unwrap(), graph);
    }

    #[test]
    fn exact_decimal_timer_boundary_and_frame_pulse() {
        let mut graph = Graph::default();
        let timer = graph.add(NodeKind::Timer, [0., 0.]).unwrap();
        let pulse = graph.add(NodeKind::FramePulse, [0., 0.]).unwrap();
        let timer_node = graph.node_mut(timer).unwrap();
        timer_node.params.insert("run".into(), 1.);
        timer_node.params.insert("interval".into(), 0.1);
        graph
            .node_mut(pulse)
            .unwrap()
            .params
            .insert("period".into(), 3.);
        let r = range(0, 3, 30);
        for (frame, expected) in [(2, 0.), (3, 1.)] {
            let result = evaluate_frame(&graph, r, frame, &|| false).unwrap();
            let expected = Tree::single(Value::Number(expected));
            assert_eq!(result.outputs[&timer].as_ref().unwrap(), &expected);
            assert_eq!(result.outputs[&pulse].as_ref().unwrap(), &expected);
        }
    }

    #[test]
    fn offline_frames_are_reproducible_bounded_and_cancellable() {
        let mut graph = Graph::default();
        let id = graph.add(NodeKind::FrameTime, [0., 0.]).unwrap();
        let r = range(0, 2, 2);
        let mut seen = Vec::new();
        evaluate_range(&graph, r, &|| false, |frame, result| {
            assert_eq!(
                result.outputs[&id].as_ref().unwrap(),
                &Tree::single(Value::Number(f64::from(frame) / 2.))
            );
            seen.push(frame);
            Ok(())
        })
        .unwrap();
        assert_eq!(seen, vec![0, 1, 2]);
        let a = evaluate_frame(&graph, r, 1, &|| false).unwrap();
        let b = evaluate_frame(&graph, r, 1, &|| false).unwrap();
        assert_eq!(a.outputs, b.outputs);
        assert!(evaluate_frame(&graph, r, 3, &|| false).is_err());
        assert!(evaluate_frame(&graph, r, 0, &|| true).is_err());
        assert!(
            evaluate_range(
                &graph,
                range(0, MAX_OFFLINE_FRAMES, 30),
                &|| false,
                |_, _| panic!("oversized range must not evaluate")
            )
            .is_err()
        );
    }
}
