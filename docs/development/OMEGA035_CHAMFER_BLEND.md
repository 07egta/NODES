# Ω035 — Chamfer / Blend Edge
Base: e0ba6a0db6947954963824bd88fcb2312ec690fe (main observed 2026-11-29 JST).
## Ownership
Integrate existing SolidCraft unequal chamfer (distance/distance and distance/angle) and restricted G2 edge blend. Do not change the vendored algorithms, fillet radius laws (Ω034), general Boolean (Ω033), or persistence schema. Append stable node IDs; preserve existing ExactChamfer and ExactFillet ports. Search returned no open matching PR; recheck overlapping shared files before merge. Existing merged integration PR #48 and related #156 reviewed.
## Sources
- https://docs.mcneel.com/rhino/8/help/en-us/commands/chamferedge.htm — Rhino 8: rails, variable setbacks, chain and trim/join; NODES initial constant-size subset is not parity.
- https://docs.mcneel.com/rhino/8/help/ja-jp/commands/blendedge.htm — Rhino 8: curvature-continuous transition, variable radius and tangent chain selection.
- https://doi.org/10.1016/0010-4485(94)90023-X — Vida, Martin, Várady (1994), parametric blending survey, abstract only; terminology/topology context, no copied implementation.
- https://github.com/07egta/NODES/pull/48 and docs/SOLIDCRAFT_CHANGES.md — vendored MIT OR Apache-2.0 SolidCraft 0.26.0, upstream 7f18150; reuse existing API only, no new dependency or third-party code.
## Implementation plan
Use sk::chamfer_sides and sk::fillet_g2 through guarded B-rep bridge, with explicit selection and bounds, no fallback from G2 to G1. For first increment select one edge, not a general corner/chain solver. First face is chosen by kernel as more upward-facing; flip swaps sides. Angles in degrees at the node, converted to radians. For a right-angle prism, removed volume is edge length times d1*d2/2; d2=d1*tan(angle). Compare actual kernel mass, not mesh-derived fallback. Reject invalid parameters and ambiguous selections rather than silently changing dimensions.
## Gates and limitations
Local container has neither cargo nor rustc on PATH and git ls-remote failed DNS. CI required; main Check run 46223150981 was in progress at observation. No performance, Windows GUI or Rhino/GH oracle verification. No general G2 corners, variable setback, arbitrary curved rails or stable persistent edge references claimed. Rhino 9-specific behavior not verified. Keep draft, no merge until required gates and review.
