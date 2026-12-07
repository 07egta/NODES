# Graph evolutionary search

Refs #404, #170 and #408 (partial only). Base `b6adb9e7688104acc1971ac87c617ca8b9fc0699`. Independent of #667 (cluster loop), #859 (conditional expression), #369 (merged expression GA), #669 (legacy aliases). CPU-only bounded optimizer; no evaluation engine, registry, GPU, Maths, AI or persistence changes. Implement standalone Rust API under optimization_nodes and adapter for validated graph snapshots. Keep existing OptEvolution and Pareto nodes unchanged. No new dependencies. Draft pending compilation, lint, tests and comparison with current main.
