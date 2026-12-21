# glTF export container and material audit (2026-12-08)

Baseline main b6e148016e1a7a6c5827b76f21647addb8bc2685 has no src/gltf_io.rs or glTF export variant. This test-only branch is stacked on #952 at 00e4d8b386b7d8a799c5c208eb68ba31281952e0, not main. #1434 already owns the nested transform, mirrored winding and analytic normal oracles; this branch does not edit its files.

## Scope
- Real write_bodies export: two independent meshes with 65,535 / 65,536 vertices, using indices 65,534 / 65,535 respectively. glTF forbids the maximum integer value of an index component type (primitive restart); 65,535 must therefore use UINT, not USHORT. The second POSITION bufferView must be aligned after the first six-byte index view.
- NODES mm, Z-up to glTF m, Y-up: (x,z,-y)/1000. Independent byte reader checks the actual positions, unsigned little-endian indices, node references and absent transform fields (identity). Native mesh has no vertex NORMAL or material field: absence is required, not claimed as attribute export.
- Document::write preserves two named PBR materials, reversed material index references, one implicit default material, MASK/BLEND, explicit unit normals and translation. The 3-byte first buffer must be followed by one zero byte when repacking into GLB; POSITION and NORMAL offsets become 4 and 40. No new renderer/material/mesh features.
- External JS parser checks both file containers; official Khronos Validator checks four files and two intentionally invalid variants (bad material reference, nonunit normal). Its JSON reports and SHA-256 hashes refer to actual emitted assets, not to recreated reference output. Warnings are recorded, errors fail. No image textures, extensions, animation, skinning, GUI rendering or Windows hardware claims.

Specification: https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html (3.4, 3.5.3, 3.6.2.4, 3.7.2.1, 3.9, 4.4). Validator: https://github.com/KhronosGroup/glTF-Validator ; pinned npm package 2.0.0-dev.3.10.

## Reproduction (PowerShell, from repository root)
Use a fresh directory to prevent stale fixture files being accepted.

```powershell
$scratch = Join-Path ([System.IO.Path]::GetTempPath()) ("nodes-gltf-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $scratch | Out-Null
$env:NODES_GLTF_EXPORT_FIXTURES = Join-Path $scratch "output"
cargo test --locked --test gltf_export_container_audit
if ($LASTEXITCODE -ne 0) { throw "Rust fixture failed" }
npm install --prefix $scratch --ignore-scripts --no-audit --no-fund gltf-validator@2.0.0-dev.3.10
if ($LASTEXITCODE -ne 0) { throw "Validator installation failed" }
node tests/fixtures/gltf_export_container_audit/validate.cjs $env:NODES_GLTF_EXPORT_FIXTURES (Join-Path $scratch "node_modules/gltf-validator")
if ($LASTEXITCODE -ne 0) { throw "External validation failed" }
```

The test is auto-discovered by Cargo. The external command is explicit (no hidden network access from Rust, no shared CI change, no production dependency). CI Check status and official validation are different gates. Authoring environment lacks cargo/rustc and cannot resolve GitHub/npm; no Rust/validator pass is claimed. Do not promote or merge until exact-head hosted checks and the external command succeed.
