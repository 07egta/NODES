# Compact desktop integration (14-inch Windows)

Start main: `b6e148016e1a7a6c5827b76f21647addb8bc2685`.

This is a coordinated integration candidate, not a third independent implementation:
- Toolbar: incorporates #1656 at `059eb813efeef5133ed3e1c09ca15bd67f8b5d95`.
- Sidebar: incorporates #1636 at `b3c2763880ded4272dbdd39db679088387f34439`.
- #1014 contains broader DPI/theme/accessibility work; only the library toggle behavior and the headless icon-rectangle fixture pattern are adapted here. No changes to theme, Melt drawing, rendering, canvas transforms, persistence, or dependencies.

The two prior drafts share src/app.rs. Do not merge them independently with this branch. Review/select one integration path; original branches remain untouched.
The upstream app.rs blob at the shared base is identical to start main. Rustfmt changes from the failed exact-head toolbar job 147404056455 and sidebar Check job 147404958733 were applied by matching original text. Additional changes still need formatting/build verification.

## Fixture matrix

| Physical client area | Scale | Logical client area |
| --- | --- | --- |
| 1024 x 768 | 100/125/150/175/200% | 1024 to 512 wide |
| 1366 x 768 | 100/125/150/175/200% | 1366 to 683 wide |
| 1920 x 1080 | 100/125/150/175/200% | 1920 to 960 wide |

Headless egui fixture checks icon bounds and overlap through resize and DPI cycles; width planner checks all supported integer widths; panel fixture checks bounds and restoration. The fixture does not prove every popup item or native mouse interaction. Windows GUI manual acceptance: File / Save / Add / Export / Edit / View / Help / overflow; switch library vs 3D on a narrow display through toolbar, menu and command palette; shrink and grow while both panels are enabled; restore dragged widths; verify inspector checkbox and short-height shelf omission; check 100–200% and mixed DPI, Japanese labels, popup clipping, and keyboard navigation. The existing selected theme and project data must remain unchanged. Do not merge without exact-head CI and manual acceptance.

No actual Windows screen capture or local cargo execution is asserted.
