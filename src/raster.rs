//! A small software z-buffer for the 3D preview.
//!
//! Triangles are rasterised into an RGBA buffer. Each pixel keeps the largest
//! `key` seen so far, where a larger key means nearer to the viewer. The key is
//! interpolated linearly in screen space. That is exact for parallel projection
//! (key = depth along the view direction) and for perspective projection
//! (key = 1 / distance from the eye), so the caller picks the key to match.
//!
//! Pixels nothing covers stay fully transparent, so the grid and background
//! drawn underneath still show through.

/// A projected corner: pixel position, depth key (larger is nearer) and colour
/// in 0..=255 per channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub key: f32,
    pub rgb: [f32; 3],
}

pub struct Frame {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
    key: Vec<f32>,
    // Optional per-pixel owner of the exact winning depth sample (0 = no owner).
    owners: Option<Vec<u32>>,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Self {
        let pixels = width.saturating_mul(height);
        Self {
            width,
            height,
            rgba: vec![0; pixels.saturating_mul(4)],
            key: vec![f32::NEG_INFINITY; pixels],
            owners: None,
        }
    }

    /// Enable depth-coherent picking without changing the colour or depth rules.
    pub fn with_picking(width: usize, height: usize) -> Self {
        let mut frame = Self::new(width, height);
        frame.owners = Some(vec![0; frame.key.len()]);
        frame
    }

    pub fn size(&self) -> [usize; 2] {
        [self.width, self.height]
    }

    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// Consume the frame, including the optional pick buffer. The owner at a
    /// pixel changes only when the same pixel wins the colour/depth test.
    pub fn into_rgba_and_owners(self) -> (Vec<u8>, Option<Vec<u32>>) {
        (self.rgba, self.owners)
    }

    /// Shade the pixels whose centres lie inside `v`, where they are nearer than
    /// what is already stored. Degenerate or non-finite triangles are skipped.
    pub fn triangle(&mut self, v: [Vertex; 3]) {
        self.triangle_with_owner(v, 0);
    }

    /// `owner` is a caller-provided nonzero index, or zero for an unpickable face.
    pub fn triangle_with_owner(&mut self, v: [Vertex; 3], owner: u32) {
        if self.width == 0 || self.height == 0 {
            return;
        }
        let [a, b, c] = v;
        let left = a.x.min(b.x).min(c.x);
        let right = a.x.max(b.x).max(c.x);
        let top = a.y.min(b.y).min(c.y);
        let bottom = a.y.max(b.y).max(c.y);
        // Clamping a completely offscreen bounding box otherwise collapses it
        // onto the border, still visiting pixels and evaluating depth/weights.
        // Reject only wholly separated screen-space boxes; crossing triangles
        // keep exactly the previous sample, depth and tie-breaking rules.
        if right < 0.0 || bottom < 0.0 || left > self.width as f32 || top > self.height as f32 {
            return;
        }
        let Some(inverse) = triangle_inverse(v) else {
            return;
        };
        let max_x = (self.width as f32 - 1.0).max(0.0);
        let max_y = (self.height as f32 - 1.0).max(0.0);
        let min_px = left.floor().clamp(0.0, max_x) as usize;
        let max_px = right.ceil().clamp(0.0, max_x) as usize;
        let min_py = top.floor().clamp(0.0, max_y) as usize;
        let max_py = bottom.ceil().clamp(0.0, max_y) as usize;
        for py in min_py..=max_py {
            let y = py as f32 + 0.5;
            for px in min_px..=max_px {
                let x = px as f32 + 0.5;
                let Some([wa, wb, wc]) = weights(v, inverse, x, y) else {
                    continue;
                };
                let key = depth_key(v, [wa, wb, wc]);
                let index = py * self.width + px;
                if !key.is_finite()
                    || key.partial_cmp(&self.key[index]) != Some(std::cmp::Ordering::Greater)
                {
                    continue;
                }
                self.key[index] = key;
                if let Some(owners) = &mut self.owners {
                    owners[index] = owner;
                }
                let channel = |i: usize| {
                    (wa * a.rgb[i] + wb * b.rgb[i] + wc * c.rgb[i]).clamp(0.0, 255.0) as u8
                };
                let offset = index * 4;
                self.rgba[offset] = channel(0);
                self.rgba[offset + 1] = channel(1);
                self.rgba[offset + 2] = channel(2);
                self.rgba[offset + 3] = 255;
            }
        }
    }
}

/// Return the same interpolated depth key the rasterizer uses at a pixel
/// centre. A click uses this instead of a triangle's average world depth.
/// Coordinates are in raster pixels, not egui points.
pub fn sample_key(v: [Vertex; 3], x: f32, y: f32) -> Option<f32> {
    let inverse = triangle_inverse(v)?;
    let w = weights(v, inverse, x, y)?;
    let key = depth_key(v, w);
    key.is_finite().then_some(key)
}

fn triangle_inverse(v: [Vertex; 3]) -> Option<f32> {
    if !v.iter().all(|p| {
        p.x.is_finite()
            && p.y.is_finite()
            && p.key.is_finite()
            && p.rgb.iter().all(|c| c.is_finite())
    }) {
        return None;
    }
    let [a, b, c] = v;
    let area = edge(a, b, c.x, c.y);
    (area.is_finite() && area.abs() >= 1.0e-9).then(|| 1.0 / area)
}

fn weights(v: [Vertex; 3], inverse: f32, x: f32, y: f32) -> Option<[f32; 3]> {
    let [a, b, c] = v;
    // The sign of the area does not matter; both windings are rendered.
    let wa = edge(b, c, x, y) * inverse;
    let wb = edge(c, a, x, y) * inverse;
    let wc = edge(a, b, x, y) * inverse;
    (wa >= 0.0 && wb >= 0.0 && wc >= 0.0).then_some([wa, wb, wc])
}

fn depth_key(v: [Vertex; 3], [wa, wb, wc]: [f32; 3]) -> f32 {
    wa * v[0].key + wb * v[1].key + wc * v[2].key
}

/// Twice the signed area of (a, b, p): positive when `p` is left of a->b.
fn edge(a: Vertex, b: Vertex, x: f32, y: f32) -> f32 {
    (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri(x: [f32; 3], y: [f32; 3], key: f32, rgb: [f32; 3]) -> [Vertex; 3] {
        std::array::from_fn(|i| Vertex {
            x: x[i],
            y: y[i],
            key,
            rgb,
        })
    }

    #[test]
    fn nearer_triangle_wins_whatever_the_order() {
        let mut frame = Frame::new(8, 8);
        let red = [255.0, 0.0, 0.0];
        let green = [0.0, 255.0, 0.0];
        let blue = [0.0, 0.0, 255.0];
        let x = [0.0, 8.0, 0.0];
        let y = [0.0, 0.0, 8.0];
        frame.triangle(tri(x, y, 1.0, red));
        frame.triangle(tri(x, y, 2.0, green));
        frame.triangle(tri(x, y, 0.5, blue));
        let rgba = frame.into_rgba();
        let i = (8 + 1) * 4;
        assert_eq!(&rgba[i..i + 4], &[0, 255, 0, 255]);
    }

    #[test]
    fn sample_key_matches_depth_buffer_for_intersecting_triangles() {
        let x = [0.0, 8.0, 0.0];
        let y = [0.0, 0.0, 8.0];
        let mut slanted = tri(x, y, 0.0, [255.0, 0.0, 0.0]);
        slanted[0].key = 6.0;
        let flat = tri(x, y, 2.5, [0.0, 255.0, 0.0]);
        let mut frame = Frame::new(8, 8);
        frame.triangle(slanted);
        frame.triangle(flat);
        let rgba = frame.into_rgba();
        for (px, py, expected) in [(0, 0, [255, 0, 0, 255]), (5, 0, [0, 255, 0, 255])] {
            let a = sample_key(slanted, px as f32 + 0.5, py as f32 + 0.5).unwrap();
            let b = sample_key(flat, px as f32 + 0.5, py as f32 + 0.5).unwrap();
            assert_eq!(a > b, expected[0] == 255);
            let index = (py * 8 + px) * 4;
            let pixel = &rgba[index..index + 4];
            // Colour interpolation may truncate by one even for constant RGB.
            assert!(pixel.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1));
        }
        assert_eq!(sample_key(slanted, 7.5, 7.5), None);
        assert_eq!(sample_key([slanted[0]; 3], 0.5, 0.5), None);
    }

    #[test]
    fn pick_buffer_matches_depth_sampling_and_keeps_rgba_identical() {
        let mut a = tri([-2.0, 8.0, 0.0], [0.0, 1.0, 8.0], 0.0, [255.0, 0.0, 0.0]);
        a[0].key = 6.0;
        let b = tri([0.0, 8.0, 0.0], [0.0, 0.0, 8.0], 2.5, [0.0, 255.0, 0.0]);
        let mut c = b;
        c.swap(1, 2);
        let invalid = [a[0]; 3];
        let faces = [(a, 1), (b, 2), (c, 3), (invalid, 4)];
        let mut plain = Frame::new(8, 8);
        let mut picking = Frame::with_picking(8, 8);
        for (face, owner) in faces {
            plain.triangle(face);
            picking.triangle_with_owner(face, owner);
        }
        let (rgba, owners) = picking.into_rgba_and_owners();
        assert_eq!(rgba, plain.into_rgba());
        let owners = owners.unwrap();
        for y in 0..8 {
            for x in 0..8 {
                let mut best = f32::NEG_INFINITY;
                let mut expected = 0;
                for (face, owner) in faces {
                    if let Some(key) = sample_key(face, x as f32 + 0.5, y as f32 + 0.5)
                        && key > best
                    {
                        best = key;
                        expected = owner;
                    }
                }
                assert_eq!(owners[y * 8 + x], expected, "pixel {x},{y}");
            }
        }
    }

    #[test]
    fn unpickable_nearer_face_clears_owner_but_ties_keep_first() {
        let x = [0.0, 4.0, 0.0];
        let y = [0.0, 0.0, 4.0];
        let mut frame = Frame::with_picking(4, 4);
        let a = tri(x, y, 1.0, [255.0; 3]);
        frame.triangle_with_owner(a, 7);
        frame.triangle_with_owner(a, 8);
        assert_eq!(frame.owners.as_ref().unwrap()[0], 7);
        frame.triangle(tri(x, y, 2.0, [0.0; 3]));
        assert_eq!(frame.owners.as_ref().unwrap()[0], 0);
        assert!(Frame::new(1, 1).into_rgba_and_owners().1.is_none());
    }

    #[test]
    fn uncovered_pixels_stay_transparent() {
        let mut frame = Frame::new(8, 8);
        frame.triangle(tri([0.0, 2.0, 0.0], [0.0, 0.0, 2.0], 1.0, [9.0, 9.0, 9.0]));
        let rgba = frame.into_rgba();
        // Pixel (7, 7) is far outside the triangle.
        let i = (7 * 8 + 7) * 4;
        assert_eq!(&rgba[i..i + 4], &[0, 0, 0, 0]);
    }

    #[test]
    fn offscreen_rejection_preserves_color_depth_and_pick_owners() {
        let mut state = 259_u32;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state
        };
        for scene in 0..24 {
            let mut frame = Frame::with_picking(16, 16);
            let mut expected = Frame::with_picking(16, 16);
            for owner in 1..=80_u32 {
                let x = (next() % 128) as f32 / 8. - 2.;
                let y = (next() % 128) as f32 / 8. - 2.;
                let w = (next() % 32 + 1) as f32 / 8.;
                let h = (next() % 32 + 1) as f32 / 8.;
                let shift = if next() % 10 < scene % 10 {
                    match next() >> 30 {
                        0 => [-32., 0.],
                        1 => [32., 0.],
                        2 => [0., -32.],
                        _ => [0., 32.],
                    }
                } else {
                    [0., 0.]
                };
                let [x, y] = [x + shift[0], y + shift[1]];
                let mut face = tri([x, x + w, x], [y, y, y + h], 1., [255., 3., 23.]);
                face[1].key = (next() % 32) as f32;
                face[2].rgb = [0., 123., 255.];
                if owner % 2 == 0 {
                    face.swap(1, 2);
                }
                frame.triangle_with_owner(face, owner);

                // Independent exhaustive pixel traversal, with no bounding-box
                // rejection: compare every color, exact depth and owner.
                let [a, b, c] = face;
                let inverse = triangle_inverse(face).unwrap();
                for py in 0..16 {
                    for px in 0..16 {
                        let Some([wa, wb, wc]) =
                            weights(face, inverse, px as f32 + 0.5, py as f32 + 0.5)
                        else {
                            continue;
                        };
                        let index = py * 16 + px;
                        let key = depth_key(face, [wa, wb, wc]);
                        if !key.is_finite() || key <= expected.key[index] {
                            continue;
                        }
                        expected.key[index] = key;
                        expected.owners.as_mut().unwrap()[index] = owner;
                        let offset = index * 4;
                        for ch in 0..3 {
                            expected.rgba[offset + ch] =
                                (wa * a.rgb[ch] + wb * b.rgb[ch] + wc * c.rgb[ch]).clamp(0., 255.)
                                    as u8;
                        }
                        expected.rgba[offset + 3] = 255;
                    }
                }
            }
            assert_eq!(frame.rgba, expected.rgba, "scene {scene}");
            assert_eq!(frame.key, expected.key, "scene {scene}");
            assert_eq!(frame.owners, expected.owners, "scene {scene}");
        }
    }

    #[test]
    #[ignore = "synthetic CPU raster throughput; run with --release --ignored --nocapture"]
    fn offscreen_raster_throughput() {
        use std::{hint::black_box, time::Instant};

        for outside in [0, 9] {
            let faces: Vec<_> = (0..10_000)
                .map(|i| {
                    let x = (i % 60) as f32 + if i % 10 < outside { 100. } else { 0. };
                    let y = (i / 60 % 60) as f32;
                    tri(
                        [x, x + 3., x],
                        [y, y, y + 3.],
                        (i % 97) as f32,
                        [8., 9., 10.],
                    )
                })
                .collect();
            for count in [100_000, 1_000_000, 10_000_000] {
                let mut frame = Frame::with_picking(64, 64);
                let start = Instant::now();
                for i in 0..count {
                    frame.triangle_with_owner(black_box(faces[i % faces.len()]), (i + 1) as u32);
                }
                let elapsed = start.elapsed();
                black_box(frame.into_rgba_and_owners());
                eprintln!(
                    "CPU raster: {}% outside, {count} triangles, {elapsed:?}",
                    outside * 10
                );
            }
        }
    }

    #[test]
    fn degenerate_triangles_are_ignored() {
        let mut frame = Frame::new(4, 4);
        frame.triangle(tri([0.0, 1.0, 2.0], [0.0, 1.0, 2.0], 1.0, [255.0; 3]));
        frame.triangle(tri([f32::NAN, 1.0, 2.0], [0.0, 1.0, 2.0], 1.0, [255.0; 3]));
        assert!(frame.into_rgba().iter().all(|v| *v == 0));
    }
}
