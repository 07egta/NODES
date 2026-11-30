# Ω097 Windows distribution

Base: `ab17547975373da0faecff34fb2eb3cfb9d5b12a`, 2026-11-29 JST. Scope: packaging and installation only, no shared graph/UI/schema/kernel changes. AGENTS, CONTRIBUTING, Cargo.toml, NODE_COVERAGE, ROADMAP, STATUS, ARCHITECTURE, LANGUAGE_POLICY, windows.yml and WINDOWS_RUNTIME reviewed. #105 (staging) and #111 (archive provenance) are closed, not evidence of implementation on main; #118/#179 concern startup, not installers. Do not overwrite those branches.

Current CI builds both MSVC binaries, but its second ZIP omits nodes-cli and the documented VCRUNTIME140.dll dependency remains. Existing CI artifacts and historical evidence are not clean-Windows GUI/installation tests.

First increment: isolated Windows x64 candidate build with explicit static CRT linkage, PE dependency check, portable package and per-user NSIS installer. Preserve user data; register only .morph Open With (GUI startup currently accepts lowercase .morph, not .morphpart). No forced defaults or automatic downloads. NSIS and PowerShell are build-only/installer-specific, not application runtime dependencies. No publishing, signing or main merges until validation.

References:
- https://doc.rust-lang.org/reference/linkage.html (crt-static; inspect actual PE, do not assume flag success)
- https://learn.microsoft.com/en-us/cpp/windows/choosing-a-deployment-method (static CRT requires rebuilding for security fixes; central redistributable generally preferred)
- https://learn.microsoft.com/en-us/windows/win32/shell/fa-file-types (OpenWithProgIds)
- https://nsis.sourceforge.io/License (zlib compressor; avoid CPL LZMA)
- https://nsis.sourceforge.io/Docs/Chapter4.html (per-user install, registry view, uninstall safety)

Local environment: no cargo/rustc, makensis, PowerShell, Wine; direct git DNS fails. GitHub connector available. Windows runner and clean Windows machine validation pending. Draft only.
