# Ω036 — B-rep Shell / Hollow / Thicken

Base at reservation: `e0ba6a0db6947954963824bd88fcb2312ec690fe` (main, 2026-11-29 JST).

Owner: Ω036 / ChatGPT. Scope: existing B-rep shell path, not mesh offset (OMEGA93 #156) or general surface offset (Ω028). Reviewed AGENTS, CONTRIBUTING, Cargo, coverage, roadmap, status, architecture, SolidCraft license/adaptation and merged #48; #140 is related operator acceptance. No shared schema or port-key changes, no new dependencies.

## Sources and initial findings
- [Rhino 8 Shell](https://docs.mcneel.com/rhino/8/help/en-us/commands/shell.htm): inward wall construction after removing selected faces; manifold solid input, retain at least one face, known self-intersection/singularity limitations.
- [Rhino 8 OffsetSrf](https://docs.mcneel.com/rhino/8/help/en-us/commands/offsetsrf.htm): signed offset, optional joining into solid; exact analytic surfaces differ from free-form fitted offsets.
- [Rhino 9 Mac help](https://docs.mcneel.com/rhino/9mac/help/en-us/commands/offsetsrf.htm): Shell also selects removed faces. No GH equivalence claimed.
- SolidCraft 0.26.0 imported via melt3D 7f18150 (MIT OR Apache-2.0; see SOLIDCRAFT_CHANGES). Existing bridge exposes top face (-1), sealed (-2), one explicit face. The convex kernel currently rejects empty opening lists despite bridge documentation. Existing curved cup and sheet tests are in tests/nurbs_kernel.rs.

## Plan
First repair the existing sealed convex path and test analytic box volumes, opening selection and invalid thickness. Validate output closure and refuse unsupported results. Keep curved, general multi-opening and nonlocal intersection certification explicitly limited. No GUI or compatibility claim.

## Verification
Local runtime cannot resolve github.com and has no cargo/rustc on PATH. Use GitHub connector for focused commits and normal Linux/Windows CI. No tests run yet. Do not merge unverified.
