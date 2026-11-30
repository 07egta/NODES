# GRASSHOPPER EXPANSION Ω18 — time, sunlight and view

This PR adds 27 deterministic item nodes without adding dependencies, new serialized value types or UI-owned mutable state.

## Compatibility and limitations

Reference: [Grasshopper 2 component list](https://www.rhino3d.com/docs/grasshopper2/specs/).

| GH2 component / capability | NODES representation |
| --- | --- |
| Date From Y/M/D, Date From Y/D, Dissect Date | DateFromYmd, DateFromYearDay, DateDissect (numeric epoch and ordered list, not native Date) |
| Time From H/M/S, Dissect Time, Time From Hours, Time From Days | TimeFromHms, TimeDissect, TimeFromHours, TimeFromDays (numeric seconds) |
| Combine Date And Time, Offset Time | CombineDateTime, OffsetDateTime (whole-second Unix timestamp; explicit offset in minutes) |
| Sunlight, Analemma | SolarAzimuth, SolarAltitude, SolarDirection, SolarAnalemma (approximate, not GH numerical parity) |
| Parallel View, Perspective View, Look At Frame | CameraParallelPoint, CameraPerspectivePoint, CameraDirection (point projection / direction only; no View object) |
| Independent extensions | ElapsedTime, FrameTime, FramePulse, AnimationEase, AnimationKeyframe, MotionVelocity, MotionAcceleration, MotionTrajectory, SolarDailyPath, SolarDaylightHours, SolarShadowPoint |

Dates use the proleptic Gregorian calendar, years 1–9999, no leap seconds. Date values are integer seconds at the date's nominal midnight relative to 1970-01-01; CombineDateTime applies a signed offset in minutes (Japan +540) and produces UTC seconds. Offsets are fixed, not IANA timezone names or DST rules. DateDissect returns UTC Y/M/D; TimeDissect accepts seconds in one day. Use the existing List Item node to extract ordered components.

Solar computation uses [NOAA's fractional-year approximation](https://gml.noaa.gov/grad/solcalc/solareqns.PDF), evaluated in UTC, with east-positive longitude, degrees and ENU (X east/Y north/Z up). SolarDailyPath samples one local day at bounded uniform time intervals, excluding the next midnight. SolarAnalemma samples every local day of the year at a fixed clock time, including leap days. Both return points on the unit sphere, including below the horizon; connect the existing point-to-curve node for a visible path. DaylightHours uses the declination at local civil noon, geometric horizon and a constant declination over that day; it is not terrain, weather or building-aware exposure. No refraction, altitude, ephemeris-grade accuracy or area union. SolarShadowPoint projects a single point to a horizontal plane along incoming sunlight; it is not a solid shadow or shadow-area solver.

FrameTime and FramePulse use explicit frame numbers, not background timers. No scheduler, live timeline, camera state mutation, render/animation playback, Make 2D, occlusion-aware silhouette, IANA DST handling or Scene asset system is implemented by this PR. The existing evaluation and preview architecture can render the resulting point data. Full UI responsiveness and numerical Grasshopper parity require separate verification. Camera projection uses an explicit up vector and vertical FOV; the perspective output is normalized XY (not clipped); orthographic output is in camera-plane units.

## Tests

The new module includes calendar bounds and leap-year tests, explicit time offset and animation tests, approximate solar season/pole invariants, bounded/cancellable solar series, camera and shadow projection tests and registry/API checks. Run cargo fmt --all --check, cargo test --locked --lib time_view_nodes, and the repository's complete required CI before merging. These tests were added, not executed in the authoring environment.
