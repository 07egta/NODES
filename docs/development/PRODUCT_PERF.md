# Product performance campaign (v1)

Refs #276, #171, #208, #210, #262. Starting main: f19b5ba7308be052fc06a8657c065667c6e0b027.
No changes to application, kernel, existing benchmarks, Cargo or save formats.
Reuse coverage_perf, geometry_numeric_benchmark, mesh_topology_benchmark and existing startup/UI instrumentation. Existing engine-perf.yml remains independent. Add a common paired-run collector, standalone fixed-fixture extension, separate opt-in Windows CI and report. No numbers are asserted before execution.

Implementation and actual verification status will be recorded here and in the draft PR. Windows physical hardware, presented FPS and Rhino/GH comparison are currently unmeasured.
