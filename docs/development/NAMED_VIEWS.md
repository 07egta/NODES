# Named viewport views

## Scope

Named views capture only the current camera: yaw, pitch, target point, projection mode, and the existing world-space zoom span. The eye position is derived from yaw/pitch, target, and the same perspective-distance convention used by the viewport. It is not stored as a second, potentially contradictory value.

The built-in 上 / 前 / 横 / 斜め / 全体 controls remain separate and unchanged. Named views are listed in their own selector; a saved name does not replace or redefine a built-in preset.

## Storage and compatibility

Named views are user preferences, not project data. They are stored under the existing viewport_named_views_v1= key in the existing settings.txt file. The established settings writer updates that key while preserving unrelated settings. No field is added to .morph, and no project codec, renderer, rasterizer, view cube, keyboard navigation, touch handling, or camera gesture path is changed.

The JSON document has version: 1 and an ordered views array. Each entry contains a unique case-insensitive name and a state object with yaw, pitch, target, orthographic, and span. Unknown fields and unsupported versions are rejected. If the stored value is malformed, the catalog is shown read-only and the original setting is not overwritten.

Limits: 32 views, 48 Unicode characters per name, finite camera values, pitch within ±90 degrees, target coordinates within the existing scene envelope, and zoom span within the current camera limits. Registering an existing name (case-insensitive) updates it in place; deletion removes only the selected named view.

## Camera state API

- Viewport::camera_state() captures the current camera without display or rendering settings.
- Viewport::restore_camera_state(state) validates the complete state before changing anything. On success it restores the camera, stops auto-rotation, prevents an initial scene fit from overriding the explicit view, and invalidates the existing projection cache.
- CameraState::camera_position() reports the eye position implied by the saved state.

## Independent fixture and regression coverage

tests/fixtures/named_views-v1.json is an independent versioned fixture. Tests cover fixture decoding/encoding, camera state and derived eye position, projection/target/zoom restoration, invalid transactional restore, case-insensitive update, deletion, name and count limits, duplicate names, unknown versions/fields, invalid camera values, and coexistence with built-in views.

Run the repository Check workflow on the exact PR head. Native GUI review should additionally verify register, update, select/restore, delete, and restart persistence on Windows. CI does not prove physical input-device behavior.
