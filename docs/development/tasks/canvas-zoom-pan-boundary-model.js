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

// Follow-up: distinguish a legal visible node anchor from a theoretical empty
// canvas point at world +/-9e6. Main model.rs:3115-3118 bounds node positions
// to +/-1e6; persistence.rs:115-119 permits pan +/-1e7 and zoom 0.1..=8.
// Use f32 renderer order, place the cursor at the actual projected node origin,
// test 7 positions x 5 pointers x 4 zooms x (400 reciprocal + 14 limit steps).
// No pan clamp should occur in this bounded visible-node matrix. The limits
// here are characterization thresholds in logical points, not a native UI
// acceptance promise. At 200% DPI, 0.707 logical points is 1.414 physical px.
// JS exp is an approximation of Rust f32 exp. Only common transform arithmetic
// is modeled; input routing, node sizes and native OS event delivery are not.
function visibleNodeMatrix() {
  const f = Math.fround;
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
  const origin = [37.25, 19.5];
  const screen = (w, s) => w.map((v, i) => f(origin[i] + f(f(v * s.z) + s.p[i])));
  const scale = (z, d) => f(clamp(f(z * f(Math.exp(f(f(clamp(d, -500, 500)) * f(.002))))), f(.1), f(2.5)));
  const initial = (w, z, c) => ({z:f(z), p:w.map((v,i)=>f(f(c[i]-origin[i])-f(v*f(z))))});
  const step = (s,c,d,mode) => {
    const z = scale(s.z,d);
    if (mode !== "main" && z === s.z) return s;
    const p = c.map((v,i)=>{
      const l = v-origin[i];
      if(mode==="f64") return f(clamp(l+(s.p[i]-l)*z/s.z,-1e7,1e7));
      const world = f(f(f(l)-s.p[i])/s.z);
      return f(clamp(f(f(l)-f(world*z)),-1e7,1e7));
    });
    return {z,p};
  };
  const error = (a,b) => Math.hypot(a[0]-b[0],a[1]-b[1]);
  const worlds = [[0,0],[125.125,-82.75],[-1e6,-1e6],[-1e6,1e6],[1e6,-1e6],[1e6,1e6],[999999.75,-999999.5]];
  const cursors = [[38.125,20.375],[936.5,20.375],[38.125,718.25],[936.5,718.25],[487.625,369.125]];
  const modes = ["main","guard","f64"];
  const results = [];
  for(const mode of modes) {
    let maxOrdinary=0,maxExtreme=0,maxSingle=0,maxPan=0,steps=0,clamped=0,where=null;
    for(const w of worlds) for(const c of cursors) for(const start of [.1,.2,1,2.5]){
      let s=initial(w,start,c);
      const anchor=screen(w,s);
      if(anchor.some((v,i)=>v<origin[i]||v>origin[i]+[900,700][i]))throw Error("anchor outside canvas");
      for(let cycle=0;cycle<200;cycle++){
        for(const d of [120,-120]){
          const before=screen(w,s); s=step(s,anchor,d,mode);const after=screen(w,s);
          const e=error(anchor,after);
          maxSingle=Math.max(maxSingle,error(before,after));maxPan=Math.max(maxPan,...s.p.map(Math.abs));steps++;
          if(s.p.some(v=>Math.abs(v)===1e7))clamped++;
          if(Math.max(...w.map(Math.abs))<1000)maxOrdinary=Math.max(maxOrdinary,e);
          else if(e>maxExtreme){maxExtreme=e;where={w,c,start,cycle,d};}
        }
      }
      for(const d of [500,500,500,500,500,-500,-500,-500,-500,-500,-500,500,500,500]){
        const before=screen(w,s);s=step(s,anchor,d,mode);const after=screen(w,s);const e=error(anchor,after);
        maxSingle=Math.max(maxSingle,error(before,after));maxPan=Math.max(maxPan,...s.p.map(Math.abs));steps++;
        if(s.p.some(v=>Math.abs(v)===1e7))clamped++;
        if(Math.max(...w.map(Math.abs))<1000)maxOrdinary=Math.max(maxOrdinary,e);
        else if(e>maxExtreme){maxExtreme=e;where={w,c,start,extreme:d};}
      }
    }
    // Project::validate accepts 8.0, but the common manual transform clamps to 2.5.
    // Model the common function only, not #1634's pointer-only outward guard.
    const saved=initial([1e6,-1e6],8,cursors[4]);const savedAnchor=screen([1e6,-1e6],saved);
    const zoomIn=step(saved,savedAnchor,120,mode);const zoomOut=step(saved,savedAnchor,-120,mode);
    if(clamped||maxPan>2501000||maxOrdinary>=.1||!(maxExtreme<=1)||steps!==57960)throw Error("visible node characterization changed");
    if(mode==="f64"&&maxExtreme>.5)throw Error("f64 extreme control changed");
    if(zoomIn.z!==2.5||zoomOut.z!==2.5)throw Error("saved zoom range characterization changed");
    results.push({mode,steps,maxOrdinary,maxExtreme,maxSingle,maxPan,clamped,where,savedZoom:{in:zoomIn.z,out:zoomOut.z,inError:error(savedAnchor,screen([1e6,-1e6],zoomIn)),outError:error(savedAnchor,screen([1e6,-1e6],zoomOut))}});
  }
  return results;
}
console.log(JSON.stringify({visibleNodes: visibleNodeMatrix()}, null, 2));
