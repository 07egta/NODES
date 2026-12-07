# Hybrid Compute: bounded preset and hardware receipts

Work record: base `db4e2d07ffa13e790e50d19e52a29ba082d2fdcd` (2026-12-07). Refs #163, #164, #171, #172, partial only.

#885 owns desktop wgpu buffer reuse/calibration; #1099 owns resident cache and policy; #1125 owns the experimental field kernels. This increment uses the existing isolated DX12/Vulkan batch engine and fixed affine WGSL kernel. It will add a bounded data-only preset and a subprocess-supervised measurement example. No desktop scheduler, graph evaluation, SDF/physics, dependency, or shader changes. Arbitrary WGSL is not enabled. No claim that host process termination preempts a GPU or hung driver.

Validation pending. Native compiler and physical GPU access are not available in the authoring environment.
