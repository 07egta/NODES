use super::{Uv, UvError, UvLayout, cross, norm, poll, sub};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackOptions {
    pub resolution: u32,
    /// Empty margin on every side of each island, in texels.
    pub padding_pixels: u32,
}

#[derive(Clone, Copy, Debug)]
struct Rect {
    min: Uv,
    max: Uv,
}

impl Rect {
    fn empty() -> Self {
        Self {
            min: [f64::INFINITY; 2],
            max: [f64::NEG_INFINITY; 2],
        }
    }

    fn include(&mut self, p: Uv) {
        for (i, value) in p.into_iter().enumerate() {
            self.min[i] = self.min[i].min(value);
            self.max[i] = self.max[i].max(value);
        }
    }

    fn triangle(p: [Uv; 3]) -> Self {
        let mut r = Self::empty();
        for uv in p {
            r.include(uv);
        }
        r
    }

    fn size(self) -> Uv {
        [self.max[0] - self.min[0], self.max[1] - self.min[1]]
    }
}

// Deterministic height-sorted shelf placement. Every island uses the same
// isotropic scale; separate rectangles (including padding) never intersect.
fn shelves(
    sizes: &[Uv],
    order: &[usize],
    scale: f64,
    margin: f64,
    mut positions: Option<&mut [Uv]>,
    stop: &dyn Fn() -> bool,
) -> Result<bool, UvError> {
    let (mut x, mut y, mut row_height) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (i, &id) in order.iter().enumerate() {
        poll(i, stop)?;
        let w = sizes[id][0] * scale + 2.0 * margin;
        let h = sizes[id][1] * scale + 2.0 * margin;
        if w > 1.0 || h > 1.0 {
            return Ok(false);
        }
        if x + w > 1.0 {
            y += row_height;
            x = 0.0;
            row_height = 0.0;
        }
        if y + h > 1.0 {
            return Ok(false);
        }
        if let Some(p) = positions.as_deref_mut() {
            p[id] = [x + margin, y + margin];
        }
        x += w;
        row_height = row_height.max(h);
    }
    Ok(true)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FaceDistortion {
    pub area_3d: f64,
    pub area_uv: f64,
    /// UV area per model-space area, divided by the atlas-wide ratio.
    /// None when all projected areas are zero.
    pub relative_area_scale: Option<f64>,
    /// Geometric mean pixel density, in texels per model unit.
    pub texels_per_unit: f64,
    /// Signed UV winding only; not a claim of a globally inverted surface.
    pub negative_uv_winding: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Distortion {
    pub faces: Vec<FaceDistortion>,
    pub total_area_3d: f64,
    pub total_area_uv: f64,
    pub mean_texels_per_unit: Option<f64>,
    pub degenerate_uv_faces: usize,
    pub negative_uv_faces: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OverlapReport {
    /// Number of broad-phase X-overlapping pairs examined.
    pub pairs_checked: usize,
    /// Positive intersection area greater than the requested threshold.
    pub overlapping_pairs: usize,
    /// Up to 32 original triangle index pairs for inspection.
    pub examples: Vec<[usize; 2]>,
    /// False if the pair budget ended the search. Counts are then lower bounds.
    pub complete: bool,
}

fn orient(a: Uv, b: Uv, c: Uv) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn intersection_area(a: [Uv; 3], b: [Uv; 3]) -> f64 {
    let direction = orient(b[0], b[1], b[2]).signum();
    if orient(a[0], a[1], a[2]) == 0.0 || orient(b[0], b[1], b[2]) == 0.0 {
        return 0.0;
    }
    // Convex polygon clipping against the three triangle half-planes.
    // Fixed-size buffers avoid per-pair allocations; a triangle clipped
    // by three lines has at most six vertices (including boundary duplicates).
    let mut points = [[0.0; 2]; 12];
    let mut next = [[0.0; 2]; 12];
    points[..3].copy_from_slice(&a);
    let mut len = 3;
    for i in 0..3 {
        if len == 0 {
            return 0.0;
        }
        let x = b[i];
        let y = b[(i + 1) % 3];
        let mut prev = points[len - 1];
        let mut dp = direction * orient(x, y, prev);
        let mut count = 0;
        for &p in &points[..len] {
            let d = direction * orient(x, y, p);
            if (dp < 0.0) != (d < 0.0) {
                let t = dp / (dp - d);
                next[count] = [
                    prev[0] + (p[0] - prev[0]) * t,
                    prev[1] + (p[1] - prev[1]) * t,
                ];
                count += 1;
            }
            if d >= 0.0 {
                next[count] = p;
                count += 1;
            }
            prev = p;
            dp = d;
        }
        std::mem::swap(&mut points, &mut next);
        len = count;
    }
    if len < 3 {
        return 0.0;
    }
    let mut twice = 0.0;
    for i in 1..len - 1 {
        twice += orient(points[0], points[i], points[i + 1]);
    }
    twice.abs() * 0.5
}

impl UvLayout {
    /// Consume the raw projection and pack its islands into the [0,1] tile.
    /// The rectangle shelf heuristic does not rotate charts or solve
    /// intra-island self-overlap. Failure returns no partial atlas.
    pub fn pack(
        mut self,
        options: PackOptions,
        stop: &dyn Fn() -> bool,
    ) -> Result<Self, UvError> {
        poll(0, stop)?;
        if self.packed_resolution.is_some() {
            return Err(UvError::AlreadyPacked);
        }
        if options.resolution == 0
            || u64::from(options.padding_pixels) * 2 >= u64::from(options.resolution)
        {
            return Err(UvError::InvalidPacking);
        }
        if self.island_count == 0 {
            self.packed_resolution = Some(options.resolution);
            return Ok(self);
        }
        let margin = f64::from(options.padding_pixels) / f64::from(options.resolution);
        let mut bounds = vec![Rect::empty(); self.island_count];
        for (i, uv) in self.corners.iter().enumerate() {
            poll(i, stop)?;
            for &p in uv {
                bounds[self.islands[i]].include(p);
            }
        }
        let mut sizes: Vec<_> = bounds.iter().map(|r| r.size()).collect();
        let span = sizes.iter().flatten().copied().fold(0.0_f64, f64::max);
        if !span.is_finite() || span <= 0.0 {
            return Err(UvError::InvalidPacking);
        }
        for (i, s) in sizes.iter_mut().enumerate() {
            poll(i, stop)?;
            for d in s {
                *d /= span;
            }
        }
        let mut order: Vec<_> = (0..sizes.len()).collect();
        order.sort_unstable_by(|&a, &b| {
            sizes[b][1]
                .total_cmp(&sizes[a][1])
                .then_with(|| sizes[b][0].total_cmp(&sizes[a][0]))
                .then_with(|| a.cmp(&b))
        });
        if !shelves(&sizes, &order, 0.0, margin, None, stop)? {
            return Err(UvError::InvalidPacking);
        }
        let mut low = 0.0;
        let mut high = 1.0;
        if shelves(&sizes, &order, high, margin, None, stop)? {
            low = high;
        } else {
            for _ in 0..40 {
                let middle = (low + high) * 0.5;
                if shelves(&sizes, &order, middle, margin, None, stop)? {
                    low = middle;
                } else {
                    high = middle;
                }
            }
        }
        let mut positions = vec![[0.0; 2]; sizes.len()];
        if low <= 0.0 || !shelves(&sizes, &order, low, margin, Some(&mut positions), stop)? {
            return Err(UvError::InvalidPacking);
        }
        for (i, uv) in self.corners.iter_mut().enumerate() {
            poll(i, stop)?;
            let id = self.islands[i];
            for p in uv {
                for (axis, value) in p.iter_mut().enumerate() {
                    *value = positions[id][axis] + (*value - bounds[id].min[axis]) / span * low;
                    if !value.is_finite() || !(0.0..=1.0).contains(value) {
                        return Err(UvError::Numeric);
                    }
                }
            }
        }
        poll(0, stop)?;
        self.packed_resolution = Some(options.resolution);
        Ok(self)
    }

    /// Measure local area distortion relative to the atlas-wide scale.
    /// Texture density is the square root of UV area / 3D area times resolution.
    pub fn distortion(&self, stop: &dyn Fn() -> bool) -> Result<Distortion, UvError> {
        poll(0, stop)?;
        let resolution = f64::from(self.packed_resolution.ok_or(UvError::NotPacked)?);
        let mut result = Distortion {
            faces: Vec::with_capacity(self.corners.len()),
            total_area_3d: 0.0,
            total_area_uv: 0.0,
            mean_texels_per_unit: None,
            degenerate_uv_faces: 0,
            negative_uv_faces: 0,
        };
        for (i, uv) in self.corners.iter().enumerate() {
            poll(i, stop)?;
            let p = self.mesh.triangles[i].map(|v| self.mesh.vertices[v as usize]);
            let area_3d = norm(cross(sub(p[1], p[0]), sub(p[2], p[0]))) * 0.5;
            let signed = orient(uv[0], uv[1], uv[2]) * 0.5;
            let area_uv = signed.abs();
            let ratio = area_uv / area_3d;
            let density = ratio.sqrt() * resolution;
            if area_3d <= 0.0
                || !area_3d.is_finite()
                || !ratio.is_finite()
                || !density.is_finite()
            {
                return Err(UvError::Numeric);
            }
            result.total_area_3d += area_3d;
            result.total_area_uv += area_uv;
            result.degenerate_uv_faces += usize::from(area_uv == 0.0);
            result.negative_uv_faces += usize::from(signed < 0.0);
            result.faces.push(FaceDistortion {
                area_3d,
                area_uv,
                relative_area_scale: None,
                texels_per_unit: density,
                negative_uv_winding: signed < 0.0,
            });
        }
        if result.total_area_3d > 0.0 {
            let ratio = result.total_area_uv / result.total_area_3d;
            let density = ratio.sqrt() * resolution;
            if !ratio.is_finite() || !density.is_finite() {
                return Err(UvError::Numeric);
            }
            result.mean_texels_per_unit = Some(density);
            if ratio > 0.0 {
                for (i, face) in result.faces.iter_mut().enumerate() {
                    poll(i, stop)?;
                    let relative = (face.area_uv / face.area_3d) / ratio;
                    if !relative.is_finite() {
                        return Err(UvError::Numeric);
                    }
                    face.relative_area_scale = Some(relative);
                }
            }
        }
        poll(0, stop)?;
        Ok(result)
    }

    /// Bounded AABB sweep followed by positive-area triangle intersection.
    /// Includes pairs within one chart; shared boundaries alone are not overlap.
    /// Threshold is expressed in normalized atlas area (not texels).
    pub fn overlaps(
        &self,
        area_threshold: f64,
        max_pair_checks: usize,
        stop: &dyn Fn() -> bool,
    ) -> Result<OverlapReport, UvError> {
        poll(0, stop)?;
        if self.packed_resolution.is_none() {
            return Err(UvError::NotPacked);
        }
        if !area_threshold.is_finite() || !(0.0..=1.0).contains(&area_threshold) {
            return Err(UvError::Numeric);
        }
        let mut bounds = Vec::with_capacity(self.corners.len());
        for (i, &uv) in self.corners.iter().enumerate() {
            poll(i, stop)?;
            bounds.push(Rect::triangle(uv));
        }
        let mut order: Vec<_> = (0..bounds.len()).collect();
        order.sort_unstable_by(|&a, &b| {
            bounds[a].min[0]
                .total_cmp(&bounds[b].min[0])
                .then_with(|| a.cmp(&b))
        });
        let mut report = OverlapReport::default();
        for (i, &a) in order.iter().enumerate() {
            poll(i, stop)?;
            for &b in &order[i + 1..] {
                if bounds[b].min[0] >= bounds[a].max[0] {
                    break;
                }
                if report.pairs_checked >= max_pair_checks {
                    return Ok(report);
                }
                poll(report.pairs_checked, stop)?;
                report.pairs_checked += 1;
                if bounds[a].max[1] <= bounds[b].min[1] || bounds[b].max[1] <= bounds[a].min[1] {
                    continue;
                }
                if intersection_area(self.corners[a], self.corners[b]) > area_threshold {
                    report.overlapping_pairs += 1;
                    if report.examples.len() < 32 {
                        report.examples.push([a.min(b), a.max(b)]);
                    }
                }
            }
        }
        poll(0, stop)?;
        report.complete = true;
        Ok(report)
    }
}
