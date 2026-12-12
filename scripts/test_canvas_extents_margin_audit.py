"""Independent Zoom Extents geometry audit; not a native GUI test.

Pinned main: ce63f51c848f4d91eea199396165a292f2e11f2d.
Source: src/canvas.rs lines 15-20, 292-305, 353-355, 656-678,
2945-2954, 4127-4135; src/model.rs Number, Helix, Reroute specs.
Run: python scripts/test_canvas_extents_margin_audit.py

The baseline tests intentionally characterize the existing clipping defect;
a green audit means the known failure was reproduced, NOT that Fit All works.
All values are logical points. Card rectangles exclude wire/annotation extents.
No production, minimap, manual zoom, layout or persistence edits.
"""

import math
import struct
import unittest


# Name, viewport size, card rectangles (x, y, width, height), expected
# baseline (zoom, left/right margin, top/bottom margin, meets 24/32 margin).
# Number: 218 x 98; Helix (four inputs): 218 x 182; Reroute: 34 x 26.
FIXTURES = (
    ('negative_only', (800, 600),
     ((-700, -500, 218, 98), (-350, -350, 34, 26)),
     (1.15, 179.2, 198.8, True)),
    ('distant_diagonal', (640, 360),
     ((-5000, -5000, 218, 98), (5000, 5000, 218, 182)),
     (0.1, -190.9, -329.1, False)),
    ('visible_but_margin_lost', (640, 360),
     ((-3000, 0, 218, 98), (3000, 0, 34, 26)),
     (0.1, 18.3, 175.1, False)),
    ('tall_card', (260, 180),
     ((100, 200, 218, 182),),
     (116 / 182, (260 - 218 * (116 / 182)) / 2, 32.0, True)),
    ('narrow_panel', (160, 90),
     ((-40, -60, 218, 182),),
     (26 / 182, (160 - 218 * (26 / 182)) / 2, 32.0, True)),
)


def f32(value):
    return struct.unpack('f', struct.pack('f', value))[0]


def main_fit(viewport, cards):
    """Transcribe pinned main's f32 fit_nodes and fit_transform arithmetic."""
    if not cards:
        return (40.0, 60.0), 1.0
    lo = tuple(min(f32(c[axis]) for c in cards) for axis in range(2))
    hi = tuple(max(f32(c[axis] + c[axis + 2]) for c in cards)
               for axis in range(2))
    width, height = (f32(hi[i] - lo[i]) for i in range(2))
    w, h = viewport
    zoom = f32(max(0.1, min(1.15,
                            f32(max(w - 48, 1) / max(width, 1)),
                            f32(max(h - 64, 1) / max(height, 1)))))
    center = tuple(f32(f32(lo[i] + hi[i]) / 2) for i in range(2))
    pan = tuple(f32(max(-1e7, min(1e7, f32(viewport[i] / 2 -
                                          f32(center[i] * zoom)))))
                for i in range(2))
    return pan, zoom


def projected_margins(viewport, cards, pan, zoom, origin=(73, 41)):
    """Independent card-edge projection; compare all FOUR margins."""
    starts = tuple(min(origin[i] + pan[i] + c[i] * zoom for c in cards)
                   for i in range(2))
    ends = tuple(max(origin[i] + pan[i] + (c[i] + c[i + 2]) * zoom
                     for c in cards) for i in range(2))
    return (starts[0] - origin[0], origin[0] + viewport[0] - ends[0],
            starts[1] - origin[1], origin[1] + viewport[1] - ends[1])


class ExtentsBaseline(unittest.TestCase):
    def test_pinned_main_margin_matrix(self):
        for name, viewport, cards, expected in FIXTURES:
            with self.subTest(name=name):
                pan, zoom = main_fit(viewport, cards)
                margins = projected_margins(viewport, cards, pan, zoom)
                target_zoom, mx, my, meets = expected
                self.assertTrue(all(math.isfinite(x) for x in (*pan, zoom)))
                self.assertAlmostEqual(zoom, target_zoom, delta=1e-6)
                for actual, target in zip(margins, (mx, mx, my, my)):
                    self.assertAlmostEqual(actual, target, delta=0.02)
                self.assertEqual(min(margins[:2]) >= 24 - 0.02 and
                                 min(margins[2:]) >= 32 - 0.02, meets)
                print(f'{name}: zoom={zoom:.6f}, margins={tuple(round(x, 3) for x in margins)}, meets={meets}')

    def test_empty_graph_resets_existing_defaults(self):
        self.assertEqual(main_fit((640, 360), ()), ((40.0, 60.0), 1.0))

    def test_maximum_fit_ceiling_can_leave_extra_margin(self):
        pan, zoom = main_fit((800, 600), ((0, 0, 34, 26),))
        self.assertAlmostEqual(zoom, 1.15, delta=1e-6)
        self.assertTrue(min(projected_margins((800, 600), ((0, 0, 34, 26),), pan, zoom)) > 32)


if __name__ == '__main__':
    unittest.main(verbosity=2)
