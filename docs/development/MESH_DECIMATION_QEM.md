# Real mesh decimation (QEM)

Base: `1daf5712ac431d53aad5bdc8fa8db1e64cde10f5`.

Scope: MeshDecimate geometry node only. Preserve legacy `cell` input and existing serialized port keys. Add explicit target triangle count, fixed boundary positions, topology and normal checks, sampled error budget and independent measurements. Display LOD (`sc-geom/simplify.rs`), tessellation and GPU instancing are excluded. No new dependency.

Status: implementation and SHA-bound validation pending.
