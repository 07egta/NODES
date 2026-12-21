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

use std::cell::RefCell;

// The CPU viewport renders on the native UI thread. Reuse its depth scratch
// between completed frames; each thread gets its own pool and may have only
// one retained depth allocation. Picking/color output stays owned by the
// caller, so no visible frame or selection data is ever reused prematurely.
const MAX_RETAINED_DEPTH_PIXELS: usize = 1_500_000;
thread_local! {
    static DEPTH_SCRATCH: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
}

fn take_depth(pixels: usize) -> Vec<f32> {
    // Large standalone requests must not evict the normal viewport scratch.
    if pixels > MAX_RETAINED_DEPTH_PIXELS {
        return vec![f32::NEG_INFINITY; pixels];
    }
    let mut key = DEPTH_SCRATCH.with(|scratch| std::mem::take(&mut *scratch.borrow_mut()));
    if key.capacity() < pixels {
        // Vec::resize can grow geometrically past the retention limit even
        // for a legal viewport size. Old depths are disposable, so allocate
        // the requested size without copying or retaining the old buffer.
        drop(key);
        return vec![f32::NEG_INFINITY; pixels];
    }
    // Reset only once, including pixels exposed again after shrinking.
    key.clear();
    key.resize(pixels, f32::NEG_INFINITY);
    key
}

fn return_depth(key: Vec<f32>) {
    // Do not keep a pathological allocation alive if another caller uses the
    // standalone rasterizer with a frame larger than the viewport's budget.
    if key.capacity() <= MAX_RETAINED_DEPTH_PIXELS {
        DEPTH_SCRATCH.with(|scratch| {
            let mut scratch = scratch.borrow_mut();
            if key.capacity() > scratch.capacity() {
                *scratch = key;
            }
        });
    }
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
            key: take_depth(pixels),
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
        let Self { rgba, key, .. } = self;
        return_depth(key);
        rgba
    }

    /// Consume the frame, including the optional pick buffer. The owner at a
    /// pixel changes only when the same pixel wins the colour/depth test.
    pub fn into_rgba_and_owners(self) -> (Vec<u8>, Option<Vec<u32>>) {
        let Self {
            rgba, key, owners, ..
        } = self;
        return_depth(key);
        (rgba, owners)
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
        let Some(inverse) = triangle_inverse(v) else {
            return;
        };
        let [a, b, c] = v;
        let max_x = (self.width as f32 - 1.0).max(0.0);
        let max_y = (self.height as f32 - 1.0).max(0.0);
        let min_x = a.x.min(b.x).min(c.x);
        let max_x_triangle = a.x.max(b.x).max(c.x);
        let min_y = a.y.min(b.y).min(c.y);
        let max_y_triangle = a.y.max(b.y).max(c.y);
        // Reject completely offscreen faces before clamping. Otherwise an
        // offscreen triangle can still visit boundary rows/columns needlessly.
        if max_x_triangle < 0.5
            || min_x > max_x + 0.5
            || max_y_triangle < 0.5
            || min_y > max_y + 0.5
        {
            return;
        }
        let min_px = min_x.floor().clamp(0.0, max_x) as usize;
        let max_px = max_x_triangle.ceil().clamp(0.0, max_x) as usize;
        let min_py = min_y.floor().clamp(0.0, max_y) as usize;
        let max_py = max_y_triangle.ceil().clamp(0.0, max_y) as usize;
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
    fn depth_scratch_is_reused_and_cleared_without_leaking_pick_owners() {
        let mut first = Frame::with_picking(16, 16);
        let depth_ptr = first.key.as_ptr();
        let face = tri([0.0, 15.0, 0.0], [0.0, 0.0, 15.0], 2.0, [255.0; 3]);
        first.triangle_with_owner(face, 42);
        let (_, owners) = first.into_rgba_and_owners();
        assert_eq!(owners.unwrap()[0], 42);

        let second = Frame::with_picking(16, 16);
        assert_eq!(second.key.as_ptr(), depth_ptr);
        assert!(second.key.iter().all(|v| *v == f32::NEG_INFINITY));
        assert!(second.owners.as_ref().unwrap().iter().all(|v| *v == 0));
        assert!(second.rgba.iter().all(|v| *v == 0));
        let _ = second.into_rgba();
        let smaller = Frame::new(2, 2);
        assert_eq!(smaller.key.len(), 4);
        assert!(smaller.key.iter().all(|v| *v == f32::NEG_INFINITY));
    }

    #[test]
    fn depth_scratch_retains_legal_growth_and_reuses_it() {
        // Isolate this test from any previous scratch on the worker thread.
        DEPTH_SCRATCH.with(|scratch| *scratch.borrow_mut() = Vec::new());
        return_depth(take_depth(1_000_000));
        let mut larger = take_depth(1_200_000);
        assert_eq!(larger.len(), 1_200_000);
        assert!(larger.capacity() <= MAX_RETAINED_DEPTH_PIXELS);
        assert!(larger.iter().all(|v| *v == f32::NEG_INFINITY));
        let ptr = larger.as_ptr();
        larger.fill(123.0);
        return_depth(larger);

        let mut smaller = take_depth(800_000);
        assert_eq!(smaller.as_ptr(), ptr);
        assert!(smaller.iter().all(|v| *v == f32::NEG_INFINITY));
        smaller.fill(456.0);
        return_depth(smaller);

        let expanded = take_depth(1_200_000);
        assert_eq!(expanded.as_ptr(), ptr);
        assert_eq!(expanded.len(), 1_200_000);
        assert!(expanded.iter().all(|v| *v == f32::NEG_INFINITY));
        return_depth(expanded);
    }

    #[test]
    fn oversized_depth_request_does_not_evict_viewport_scratch() {
        DEPTH_SCRATCH.with(|scratch| *scratch.borrow_mut() = Vec::new());
        let normal = take_depth(1_000_000);
        let ptr = normal.as_ptr();
        return_depth(normal);
        let mut oversized = take_depth(MAX_RETAINED_DEPTH_PIXELS + 1);
        assert_eq!(oversized.len(), MAX_RETAINED_DEPTH_PIXELS + 1);
        assert_ne!(oversized.as_ptr(), ptr);
        oversized[0] = 19.0;
        return_depth(oversized);
        let normal = take_depth(1_000_000);
        assert_eq!(normal.as_ptr(), ptr);
        assert!(normal.iter().all(|v| *v == f32::NEG_INFINITY));
        return_depth(normal);
    }

    #[test]
    fn depth_resize_keeps_colour_and_owner_output_exact() {
        DEPTH_SCRATCH.with(|scratch| *scratch.borrow_mut() = Vec::new());
        let face = tri([0.0, 12.0, 0.0], [0.0, 0.0, 12.0], 3.0, [255.0; 3]);
        let near = tri([0.0, 12.0, 0.0], [0.0, 0.0, 12.0], 4.0, [0.0, 255.0, 0.0]);
        for (w, h) in [(8, 8), (16, 12), (4, 4), (16, 12), (8, 8)] {
            let mut frame = Frame::with_picking(w, h);
            assert!(frame.key.iter().all(|v| *v == f32::NEG_INFINITY));
            frame.triangle_with_owner(face, 17);
            frame.triangle_with_owner(near, 23);
            let (rgba, owners) = frame.into_rgba_and_owners();
            let owners = owners.unwrap();

            // Fresh allocation is the independent storage control.
            let mut reference = Frame {
                width: w,
                height: h,
                rgba: vec![0; w * h * 4],
                key: vec![f32::NEG_INFINITY; w * h],
                owners: Some(vec![0; w * h]),
            };
            reference.triangle_with_owner(face, 17);
            reference.triangle_with_owner(near, 23);
            assert_eq!(rgba, reference.rgba);
            assert_eq!(owners, reference.owners.unwrap());
        }
    }

    // The pinned-main implementation, only for the opt-in paired benchmark.
    fn legacy_take_depth(pixels: usize) -> Vec<f32> {
        let mut key = DEPTH_SCRATCH.with(|scratch| std::mem::take(&mut *scratch.borrow_mut()));
        key.resize(pixels, f32::NEG_INFINITY);
        key.fill(f32::NEG_INFINITY);
        key
    }

    #[test]
    #[ignore = "release-only paired depth-buffer allocation/reset microbenchmark"]
    fn benchmark_depth_resize_scratch() {
        use std::hint::black_box;
        use std::time::Instant;

        // Measure the depth scratch only, not full frames or GPU presents.
        // Alternate order between repetitions; discard one warmup cycle.
        for (case, sizes) in [
            ("steady", [1_200_000; 7]),
            (
                "resize",
                [
                    1_000_000, 1_200_000, 1_200_000, 800_000, 1_500_000, 1_500_000, 1_000_000,
                ],
            ),
        ] {
            for repeat in 0..3 {
                for new in [repeat % 2 != 0, repeat % 2 == 0] {
                    DEPTH_SCRATCH.with(|scratch| *scratch.borrow_mut() = Vec::new());
                    let mut samples = Vec::new();
                    let mut max_capacity = 0;
                    let mut growth_requests = 0;
                    for cycle in 0..21 {
                        for pixels in sizes {
                            let capacity =
                                DEPTH_SCRATCH.with(|scratch| scratch.borrow().capacity());
                            let start = Instant::now();
                            let key = if new {
                                take_depth(pixels)
                            } else {
                                legacy_take_depth(pixels)
                            };
                            black_box(key.as_slice());
                            let used_capacity = key.capacity();
                            return_depth(key);
                            let elapsed = start.elapsed().as_secs_f64() * 1000.0;
                            if cycle != 0 {
                                samples.push(elapsed);
                                max_capacity = max_capacity.max(used_capacity);
                                if capacity < pixels {
                                    growth_requests += 1;
                                }
                            }
                        }
                    }
                    samples.sort_by(f64::total_cmp);
                    let p50 = samples[samples.len() / 2];
                    let p95 = samples[(samples.len() * 95).div_ceil(100) - 1];
                    println!(
                        "DEPTH_RESIZE case={case} new={new} repeat={repeat} samples={} p50_ms={p50:.6} p95_ms={p95:.6} max_capacity_bytes={} growth_requests={growth_requests}",
                        samples.len(),
                        max_capacity * std::mem::size_of::<f32>()
                    );
                }
            }
        }
    }

    #[test]
    fn completely_offscreen_triangles_do_not_modify_depth_or_picking() {
        let mut frame = Frame::with_picking(8, 8);
        for (x, y) in [
            ([-100.0, -50.0, -10.0], [0.0, 4.0, 8.0]),
            ([10.0, 50.0, 100.0], [0.0, 4.0, 8.0]),
            ([0.0, 4.0, 8.0], [-100.0, -50.0, -10.0]),
            ([0.0, 4.0, 8.0], [10.0, 50.0, 100.0]),
        ] {
            frame.triangle_with_owner(tri(x, y, 1.0, [255.0; 3]), 99);
        }
        let (rgba, owners) = frame.into_rgba_and_owners();
        assert!(rgba.iter().all(|v| *v == 0));
        assert!(owners.unwrap().iter().all(|v| *v == 0));
    }

    #[test]
    fn edge_pixel_centres_remain_visible_after_offscreen_culling() {
        let mut frame = Frame::with_picking(8, 8);
        // The last raster pixel is sampled at 7.5, not at width - 1.
        let right = tri([7.25, 8.0, 7.25], [0.0, 0.0, 8.0], 1.0, [255.0; 3]);
        frame.triangle_with_owner(right, 77);
        let (rgba, owners) = frame.into_rgba_and_owners();
        assert_eq!(owners.unwrap()[3 * 8 + 7], 77);
        assert_eq!(rgba[(3 * 8 + 7) * 4 + 3], 255);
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
    fn degenerate_triangles_are_ignored() {
        let mut frame = Frame::new(4, 4);
        frame.triangle(tri([0.0, 1.0, 2.0], [0.0, 1.0, 2.0], 1.0, [255.0; 3]));
        frame.triangle(tri([f32::NAN, 1.0, 2.0], [0.0, 1.0, 2.0], 1.0, [255.0; 3]));
        assert!(frame.into_rgba().iter().all(|v| *v == 0));
    }
}
