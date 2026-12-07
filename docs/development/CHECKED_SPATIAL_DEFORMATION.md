# Checked spatial deformation (2026-12-07)

Base: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. Scope: nonlinear point/curve/mesh maps, not affine transforms or SubD edits.
Reference: Rhino 9 public UDT feature overview (https://docs.mcneel.com/rhino/9/help/en-us/seealso/sak_udt.htm).
PR #219 was closed without merging; #372 introduced Flow and open #820 owns its rail-frame correction. Keep gh_flow.rs unchanged. #896/#979/#995/#999/#994 touch shared engine/generative sources: modify only the existing nonlinear dispatch arms and associated private bounds helper; no shared affine changes. Issue #259 is a wider geometry tracker, not closed by this work. Issue #666 local radial deformation and #724 SubD Forms are separate.

Plan: independent checked local-frame axial maps (Bend, Twist, Taper, Stretch), bounded 8-corner spatial cage, preserving topology and explicit sampled-curve semantics; wire existing Bend/Taper/Twist nodes to them without changing saved port keys. Stretch/cage are initially Rust API only, not new graph nodes. Exact B-rep/NURBS refitting and global mesh self-intersection certification are not part of this increment.

Native Cargo, rustc, and direct GitHub DNS are unavailable in this environment. Use GitHub connector and draft PR; no unmeasured performance or compatibility claims. 
