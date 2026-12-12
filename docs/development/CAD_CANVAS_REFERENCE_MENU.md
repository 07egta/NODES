# Canvas CAD reference menu (dependent UI only)

The independent CAD scene is not in main as of
b6e148016e1a7a6c5827b76f21647addb8bc2685. This PR is stacked on #1864
(pinned 060ab215eb232e42fb1d17bfea27fd3cb9b55dae), which owns the shared
typed operation and Inspector picker, and depends on #1134 and #1222.
The earlier standalone implementation in this branch was removed to
avoid duplication. The merge commit is confined to this private feature
branch; neither parent nor main is modified.

The canvas input right-click menu uses the same supports/assign API as
the Inspector. Only unconnected, non-frozen, enabled geometry inputs
offer the picker. The list uses object IDs and names, and scrolls without
decoding each object. A selection is checked by the existing assignment
operation after canvas traversal; a stale document epoch is ignored.
Close the menu or select cancel without changing the graph. To replace
a reference, disconnect the existing wire explicitly; the old reference
node is retained by the scene contract. No live viewport picking.

Regression fixtures: the real headless egui input-port context menu,
epoch guard across graph replacement, shared assignment, occupied port,
deleted object and disabled target. #1864 covers geometry type mismatch,
Point/Curve/Mesh/Surface evaluation and save/reload, cancellation and
cycle rollback. No independent geometry, Bake, persistence or topology
changes. Verify the exact head with the required Check workflow and
Windows interactive operation after the dependencies are integrated.
