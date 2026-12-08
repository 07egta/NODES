# CAD object references on existing geometry inputs

Main inspected: b6e148016e1a7a6c5827b76f21647addb8bc2685.
This increment is stacked on #1222 (98a684a8be438ce9e5f8871564aedf6338bb83ae)
and depends on #1134. Main does not yet provide independent CAD objects.
No changes to the parent branches, topology IDs, Bake codec, scene storage,
value types, evaluator, or graph schema.

Right-click a Point, Curve, Surface, Mesh or other supported geometry input
and choose CAD オブジェクトを参照…. Choose by document object ID and name.
The operation checks the actual geometry type (not Reroute's Any), reuses
cad_reference and cad_connect, and publishes the staged project only on
success. An existing input wire is replaced, but the previous source
remains available to other consumers. A reference is an explicit-refresh
snapshot as defined by the existing scene API, not a live topology link.

Cancellation is closing the menu or choosing 選択を取り消す. A deleted
object or target, incompatible type, disabled/fixed target, invalid input,
cycle or failed reference creation leaves the project unchanged. The menu's
widget identity incorporates the existing graph-replacement epoch.

Main currently has ParamPoint, ParamCurve and ParamMesh; Surface is
available as typed input ports, not a standalone ParamSurface. The operation
uses the existing input contract and never registers a new node kind.
Selection uses the document list because the scene-backed viewport and
direct CAD command integration are still pending in the dependency PRs.

Regression fixture: cargo test --locked --test cad_parameter_reference
No claim of Windows GUI interaction or CI success until observed.
