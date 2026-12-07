# Timeline transport (Issue #402)

The Timer node remains a pure function of elapsed seconds, interval and run.
The timeline is an opt-in, document-local UI session. It does not add a node
kind or serialize settings, and does not change graph evaluation or rendering.

## UI
Open **時間** in the status bar. Set inclusive start/end frame, integer FPS
(1–240), playback mode and looping. Play begins at the selected frame (or
start); pause freezes the most recently requested frame, Stop rewinds to start,
and 手入力に戻す restores saved input values. Seeking pauses. A closed window
pauses; replacing/recovering a project clears the session. The initial project
loads with no time override.

* Real time: monotonic elapsed time converted to an integer frame relative to
  the resume anchor; obsolete frames are skipped. Time is frame/FPS, with
  quantization up to one frame plus the preview sampling delay.
* Fixed step: one frame per idle evaluation opportunity, even if a calculation
  takes many seconds. No dropped frames; playback may be slower than nominal FPS.
* Both use at most 10 automatic submissions per second (100 ms minimum between
  submissions), or the requested FPS if slower, only when the existing worker
  has no pending/in-flight work.
  User edits and manual seeks use the existing coalescing path. No timer thread,
  no retry loop, no queue of missed frames. Expensive graphs can still occupy
  the worker while playback is active. Pause before geometry export/editing.
* A single-frame range cannot repeatedly play. At the inclusive end, playback
  stops unless looping; a loop wraps back to start.

## Inputs
Only evaluation copies of top-level enabled, non-baked nodes are affected:
Timer (unwired elapsed), FrameTime (unwired frame and, if also unwired, FPS),
FramePulse (unwired frame), AnimationKeyframe (unwired time). Connected inputs
always win; a wired FrameTime FPS may therefore differ from timeline FPS.
A Timer with a constant zero run flag alone does not request automatic ticks;
a wired run flag is conservatively considered potentially active.
Existing node bounds remain (Timer minimum interval 0.1s, maximum 10,000 ticks).
The inspector shows saved values, not transient snapshot overrides. Cluster
internals, arbitrary numeric inputs and stateful simulation are not time-driven
by this feature. Use explicit wires to pass time into them.

## Offline evaluation
Use `nodes::timeline::FrameRange::new`, `frame_snapshot`,
`evaluate_frame`, or `evaluate_range`. These accept explicit frame numbers;
`evaluate_range` processes at most 10,000 inclusive frames sequentially,
calls the supplied consumer per complete frame and checks cancellation through
the existing restricted graph API. No output images or export files are created.
The offline API inherits the graph API's restrictions on scripts, clusters,
external data and other untrusted graph features. It does not claim that
timing/diagnostic metadata is deterministic, only the graph inputs and pure outputs.

## Regression coverage
Synthetic Instant tests cover pause/resume, exact frame boundaries, skipped
frames, fixed-step backlog prevention, inclusive loops, single-frame ranges,
maximum bounds, low-FPS cadence and submission throttling. Graph tests cover
wired, baked and disabled nodes, saved values, exact decimal timer boundaries,
frame pulses, frame snapshots, deterministic offline outputs, cancellation
and range limits. CI and native UI testing are still required.
