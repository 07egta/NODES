# Provenance of the restored STEP test corpus

These files are test inputs only. They are not application source or release-package assets.

- The 17 STEP files in `../step-conformance/` are the original generated fixtures
  from [step-conformance at 96f30bb](https://github.com/dan335/step-conformance/tree/96f30bbe09549ef37dbd0a956d70bd8a183fd5d2/corpus/generated),
  under [CC0 1.0](../step-conformance/LICENSE-CC0). Their Git blobs match the vendoring
  source, [07egta/melt3D at 7f18150](https://github.com/07egta/melt3D/tree/7f18150bdcc156944fee71617705d66213757dab/tests/step-conformance).
- `rod_doubled_edge.step` was generated with public SolidCraft commands, as described
  in [the original fixture description](README.md). Its blob is unchanged from
  [SolidCraft commit 743accc](https://github.com/tangency-labs/solidcraft/blob/743accca7a7145452908eeb2979713a9714f3def/tests/step-regressions/rod_doubled_edge.step)
  and the same Melt 3D vendoring source. The SolidCraft contributors’ original
  [MIT license text](LICENSE-MIT) is retained here for this fixture and description.

The existing kernel expectations are unchanged. The repository checkout now
contains the files previously referenced only by `include_str!`.
