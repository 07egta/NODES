# Ω078 — GHX conversion safety and 3DM boundary (2026-11-29 JST)

Base: ab17547975373da0faecff34fb2eb3cfb9d5b12a (main, #158). AI: ChatGPT.
Read AGENTS.md, CONTRIBUTING.md, Cargo.toml, NODE_COVERAGE.md, ROADMAP.md,
docs/development/STATUS.md, docs/ARCHITECTURE.md, docs/DEPENDENCIES.md, src/ghx.rs,
existing synthetic fixtures and related PRs #6, #57, #155, #48 and issue #202.
#57 and #155 are already merged. #202 owns shared graph endpoint/fan-in work;
do not change graph schema/registry or duplicate that work. #196 owns 3MF.
Base Check 46224023149 was in progress when inspected.

## Scope

- Preserve exact GHX source and unknown objects in inert inspection JSON.
- Expose whether strict native conversion can actually construct a project, independently
  of candidate GUID counts; distinguish local structural acceptance from GH numerical equivalence.
- Reject unrecognized semantic structure rather than quietly dropping it; add regressions.
- No imported scripts, SDK, dependency, graph schema or GUI architecture changes.
- Binary GH, GHX export, editable unknown placeholders, 3DM entity I/O and external runtime
  comparison remain outside this checkpoint.

## Research

- GH1 archive API documents distinct XML and binary serialization, not a complete wire format:
  https://developer.rhino3d.com/api/gh1/type/gh-io.serialization.gh-archive/
- GH2 public docs are a separate specification; retrieved build 9.3.26332.6001
  (2026-11-28 export). Do not infer GH1 archive or GUID equivalence:
  https://www.rhino3d.com/docs/grasshopper2/
- openNURBS official guide documents 3DM versions 1–8; version 1 read-only;
  no evidence here that version 9 writes/reads are supported by the selected SDK:
  https://developer.rhino3d.com/en/guides/opennurbs/getting-started/
- Official SDK license is MIT: https://developer.rhino3d.com/en/license/
  License policy may permit openNURBS in principle, but it is C++ and the exact pinned
  source, third-party notices, build and distribution need a separate audit.
  No SDK source or new dependency imported. A Rust adapter is not permission to
  replace the core geometry kernel. Sample 3DM files are linked in the guide;
  exact versions, rights and hashes must be checked before storing fixtures.
- openNURBS scope is model transfer, not a replacement for SolidCraft:
  https://developer.rhino3d.com/guides/opennurbs/what-is-opennurbs/

Local container has no cargo/rustfmt and cannot resolve github.com. Use the GitHub
connector for focused commits; CI must establish compilation and lint results.
No Rhino/GH runtime or versioned externally generated fixtures were available.
No claim of compatibility VERIFIED. No main push or merge.
