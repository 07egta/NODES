// Independent arithmetic characterization, not a production Rust or GUI test.
// Pinned main ce63f51c848f4d91eea199396165a292f2e11f2d, src/canvas.rs
// lines 353-358, 2993-2998. Source models: main (f32 inverse/forward),
// guard (#997 common transform, #1634 outward pointer guard), f64 (#1631).
// Guard mode models the common unchanged-scale check, NOT the entire #1634 input route.
// #1631/#1634/#1214 already own actual input and ordinary zoom regressions.
// This standalone boundary audit adds no app/workflow/DPI/camera changes.
// Run: node docs/development/tasks/canvas-zoom-pan-boundary-model.js
// Numeric errors are logical points; cap cases are theoretical projections, not
// physical Windows measurements. A successful run reproduces the known limitation,
// not a passing production anchor contract. Normal and feasible near-cap controls
// distinguish unavoidable cap loss from a general formula error. For integration,
// agree on rejecting infeasible zoom or reducing the requested scale before clamping
// pan, then add real Rust assertions to the chosen existing candidate. Preserve the
// current pan and zoom limits; do not merge competing implementations.
function run() {
  const f = Math.fround;
  const cap = x => Math.max(-1e7, Math.min(1e7, x));
  const clamp = (x, lo, hi) => Math.max(lo, Math.min(hi, x));
  const nextScale = (z, d) => f(clamp(f(z * f(Math.exp(f(f(clamp(d, -500, 500)) * f(.002))))), f(.1), f(2.5)));
  // Approximate Rust f32::exp by correctly rounding JS Math.exp.
  // The saturation and cap fixtures below do not depend on its last bit.
  const make = (z, p) => ({ z: f(z), p: p.map(f) });
  const idealPan = (s, z, o, c) => c.map((v, i) => {
    const l = v - o[i];
    return l + (s.p[i] - l) * z / s.z;
  });
  function step(s, o, c, d, mode) {
    const z = nextScale(s.z, d);
    if (mode !== "main" && z === s.z) return s;
    if (mode === "f64") return { z, p: idealPan(s, z, o, c).map(v => f(cap(v))) };
    // src/canvas.rs: to_world, then zoom_about, with per-operation f32 rounding.
    return { z, p: c.map((v, i) => {
      const l = f(v - o[i]);
      const world = f(f(l - s.p[i]) / s.z);
      return f(cap(f(l - f(world * z))));
    }) };
  }
  function error(s, t, o, c) {
    // Independent f64 forward projection of the world point at the initial cursor.
    return Math.hypot(...c.map((v, i) => {
      const world = (v - o[i] - s.p[i]) / s.z;
      return o[i] + world * t.z + t.p[i] - v;
    }));
  }
  const assert = (ok, message) => { if (!ok) throw new Error(message); };
  const modes = ["main", "guard", "f64"];
  const origin = [37, 19];
  const corners = [[38, 20], [936, 20], [38, 718], [936, 718], [487, 369]];
  const results = [];
  for (const mode of modes) {
    let ordinaryMax = 0, ordinaryReturn = 0, capMin = Infinity, capMax = 0, capReturnMin = Infinity, capCases = 0, feasibleCases = 0;
    for (const cursor of corners) {
      const initial = make(1, [-20, 35]);
      let s = initial;
      for (let i = 0; i < 200; i++) {
        s = step(s, origin, cursor, 120, mode);
        ordinaryMax = Math.max(ordinaryMax, error(initial, s, origin, cursor));
        s = step(s, origin, cursor, -120, mode);
        ordinaryReturn = Math.max(ordinaryReturn, error(initial, s, origin, cursor));
      }
      for (const x of [-1, 1]) for (const y of [-1, 1]) {
        // The initial world point is inside +/-1e7 on both axes; pan is legal.
        const large = make(1, [x * 9e6, y * 9e6]);
        const inward = step(large, origin, cursor, -120, mode);
        assert(idealPan(large, inward.z, origin, cursor).every(v => Math.abs(v) <= 1e7), "inward anchor must be feasible");
        assert(error(large, inward, origin, cursor) < 3, "feasible large-coordinate anchor drift >3 logical points");
        feasibleCases++;
        const outward = step(large, origin, cursor, 500, mode);
        assert(outward.z === f(2.5), "expected upper zoom limit");
        const needed = idealPan(large, outward.z, origin, cursor);
        assert(needed.every(v => Math.abs(v) > 1e7), "outward anchor is infeasible with current pan cap");
        assert(outward.p.every(v => Math.abs(v) === 1e7), "pan must stay bounded");
        const e = error(large, outward, origin, cursor);
        capMin = Math.min(capMin, e);
        capMax = Math.max(capMax, e);
        // Reverse to nearly the original zoom: the lost anchor cannot be recovered
        // by a reciprocal gesture once the independently clamped pan lost information.
        const returned = step(outward, origin, cursor, -Math.log(2.5) / .002, mode);
        assert(Math.abs(returned.z - 1) < 1e-6, "expected approximately initial zoom");
        capReturnMin = Math.min(capReturnMin, error(large, returned, origin, cursor));
        capCases++;
      }
    }
    const saturated = make(.1, [12345.678, -12345.678]);
    const satCursor = [1000.125, 1000.125]; // use an enlarged canvas for this point
    const after = step(saturated, origin, satCursor, -500, mode);
    const saturationDrift = error(saturated, after, origin, satCursor);
    assert(ordinaryMax < .1 && ordinaryReturn < .1, "ordinary reciprocal control drift");
    assert(capMin > 1e7 && capReturnMin > 1e6, "expected documented boundary limitation");
    assert(mode === "main" ? saturationDrift > 0 : saturationDrift === 0, "saturation witness changed");
    results.push({mode, ordinaryCycles: corners.length * 200, ordinaryMax, ordinaryReturn, feasibleCases, capCases, capMin, capMax, capReturnMin, saturationDrift});
  }
  return results;
}
console.log(JSON.stringify(run(), null, 2));
