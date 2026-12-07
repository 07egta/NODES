# Desktop DPI and accessibility

Base: `7873f09f3c090fc8085627d0319a31f32060191e` (main at initial audit).

Refs #208, #684 (partial). Existing #240, #189, #248 and #834 already address theme, zoom and shelf; #807 and #884 cover palettes. This increment targets the top toolbar, its focus and text contrast, and the help scale control. No renderer, canvas gestures, translation, persistence schema or shelf changes. No dependency on other PRs.

Native Windows and CI validation pending. This environment cannot clone GitHub or execute Cargo; no screenshots are claimed.
