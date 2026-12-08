//! Bounded, offline-only 2.5D flat-end cutter preview in work coordinates.
//!
//! This is a geometric model, not a machine program or a safety certificate.
//! Stock top is Z=0. All distances are millimetres.

use solidcraft_geom::{Aabb2, Vec2, Vec3};
use solidcraft_sketch::{Shape, intersections};

const TOL: f64 = 1e-6;
const MAX_COORD: f64 = 1e6;
const MAX_OBSTACLES: usize = 64;
const MAX_ROWS: usize = 4096;
const MAX_LAYERS: usize = 256;
const MAX_MOVES: usize = 100_000;
const MAX_GRID_CELLS: usize = 262_144;
const MAX_GRID_WORK: usize = 10_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Units {
    Millimetres,
    Inches,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Pocket,
    InnerContour,
    OuterContour,
}

/// Islands are full-depth protected parts of the pocket, not removal targets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Island {
    Rectangle(Aabb2),
    Circle { center: Vec2, radius: f64 },
}

/// Conservative vertical fixture prism, from below the stock to top_z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fixture {
    pub footprint: Aabb2,
    pub top_z: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveKind {
    Traverse,
    Plunge,
    Cut,
    Retract,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub kind: MoveKind,
    pub from: Vec3,
    pub to: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    Island(usize),
    Fixture(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CamError {
    UnsupportedUnits,
    InvalidInput,
    OutsideStock,
    ToolDoesNotFit,
    InsufficientClearance(usize),
    Collision { obstacle: Obstacle, path: usize },
    NoPath,
    WorkLimit,
    Cancelled,
}

/// Estimated interval under the ideal cylindrical swept-tool model.
/// Numerical estimates, not formally certified interval arithmetic.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StockEstimate {
    pub remaining_min_mm3: f64,
    pub remaining_max_mm3: f64,
    pub cell_size_mm: Vec2,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub moves: Vec<Move>,
    pub stock: StockEstimate,
    /// Always true: holder, spindle, workholding, cutting mechanics and machine
    /// motion have not been verified. No machine output is provided.
    pub machine_unverified: bool,
}

#[derive(Clone, Debug)]
pub struct Job {
    pub units: Units,
    pub operation: Operation,
    pub stock: Aabb2,
    pub target: Aabb2,
    pub stock_thickness: f64,
    pub tool_radius: f64,
    pub depth: f64,
    pub stepdown: f64,
    pub stepover: f64,
    pub clearance_z: f64,
    pub islands: Vec<Island>,
    pub fixtures: Vec<Fixture>,
    pub grid: [usize; 2],
}

fn bounded(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_COORD
}

fn positive(v: f64) -> bool {
    bounded(v) && v > TOL
}

fn valid_box(b: Aabb2) -> bool {
    [b.min.x, b.min.y, b.max.x, b.max.y]
        .into_iter()
        .all(bounded)
        && b.size().x > TOL
        && b.size().y > TOL
}

fn encloses(outer: Aabb2, inner: Aabb2) -> bool {
    outer.contains(inner.min) && outer.contains(inner.max)
}

fn corners(b: Aabb2) -> [Vec2; 5] {
    let a = b.min;
    let c = b.max;
    [a, Vec2::new(c.x, a.y), c, Vec2::new(a.x, c.y), a]
}

fn check_cancel(cancel: &dyn Fn() -> bool) -> Result<(), CamError> {
    if cancel() {
        Err(CamError::Cancelled)
    } else {
        Ok(())
    }
}

impl Island {
    fn bounds(self) -> Aabb2 {
        match self {
            Self::Rectangle(b) => b,
            Self::Circle { center, radius } => Aabb2 {
                min: center,
                max: center,
            }
            .inflated(radius),
        }
    }

    fn valid(self) -> bool {
        match self {
            Self::Rectangle(b) => valid_box(b),
            Self::Circle { center, radius } => {
                bounded(center.x) && bounded(center.y) && positive(radius)
            }
        }
    }

    /// Infinite scan-line intersection with the compensated island. Rectangles
    /// use the existing AABB offset; circles use the sketch intersection API.
    fn excluded_x(self, line: Shape, y: f64, pad: f64) -> Option<[f64; 2]> {
        match self {
            Self::Rectangle(b) => {
                let b = b.inflated(pad);
                (b.min.y <= y && y <= b.max.y).then_some([b.min.x, b.max.x])
            }
            Self::Circle { center, radius } => {
                let circle = Shape::Round {
                    c: center,
                    r: radius + pad,
                    start: 0.0,
                    sweep: std::f64::consts::TAU,
                };
                let roots = intersections(&line, &circle);
                match roots.as_slice() {
                    [a, b] => Some([a.x.min(b.x), a.x.max(b.x)]),
                    _ => None,
                }
            }
        }
    }

    fn hits(self, a: Vec2, b: Vec2, radius: f64) -> bool {
        match self {
            Self::Rectangle(rect) => box_hits(rect, a, b, radius),
            Self::Circle {
                center,
                radius: island_radius,
            } => Shape::Line { a, b }.dist(center) <= island_radius + radius,
        }
    }
}

/// Conservative square expansion of a rectangular obstacle. A path's AABB
/// encloses its entire straight segment, including endpoints and collinearity.
fn box_hits(rect: Aabb2, a: Vec2, b: Vec2, radius: f64) -> bool {
    let path: Aabb2 = [a, b].into_iter().collect();
    rect.inflated(radius).meets(&path)
}

impl Job {
    fn validate(&self) -> Result<usize, CamError> {
        if self.units != Units::Millimetres {
            return Err(CamError::UnsupportedUnits);
        }
        if !valid_box(self.stock)
            || !valid_box(self.target)
            || ![
                self.stock_thickness,
                self.tool_radius,
                self.depth,
                self.stepdown,
                self.stepover,
                self.clearance_z,
            ]
            .into_iter()
            .all(positive)
            || self.depth > self.stock_thickness
            || self.stepover > 2.0 * self.tool_radius
            || self.clearance_z <= TOL
        {
            return Err(CamError::InvalidInput);
        }
        if !encloses(self.stock, self.target) {
            return Err(CamError::OutsideStock);
        }
        if self.islands.len() > MAX_OBSTACLES || self.fixtures.len() > MAX_OBSTACLES {
            return Err(CamError::WorkLimit);
        }
        for island in &self.islands {
            if !island.valid() || !encloses(self.target, island.bounds()) {
                return Err(CamError::InvalidInput);
            }
        }
        for (i, fixture) in self.fixtures.iter().enumerate() {
            if !valid_box(fixture.footprint) || !bounded(fixture.top_z) || fixture.top_z < 0.0 {
                return Err(CamError::InvalidInput);
            }
            if self.clearance_z <= fixture.top_z + TOL {
                return Err(CamError::InsufficientClearance(i));
            }
        }
        let cells = self.grid[0]
            .checked_mul(self.grid[1])
            .ok_or(CamError::WorkLimit)?;
        if cells == 0 || cells > MAX_GRID_CELLS {
            return Err(CamError::WorkLimit);
        }
        let levels = (self.depth / self.stepdown).ceil();
        if levels > MAX_LAYERS as f64 {
            return Err(CamError::WorkLimit);
        }
        Ok(levels as usize)
    }

    fn paths(&self, cancel: &dyn Fn() -> bool) -> Result<Vec<Vec<Vec2>>, CamError> {
        let offset = self.tool_radius + TOL;
        let center = match self.operation {
            Operation::Pocket | Operation::InnerContour => self.target.inflated(-offset),
            Operation::OuterContour => self.target.inflated(offset),
        };
        if center.size().x <= TOL || center.size().y <= TOL {
            return Err(CamError::ToolDoesNotFit);
        }
        let allowed = self.stock.inflated(-self.tool_radius);
        if !encloses(allowed, center) {
            return Err(CamError::OutsideStock);
        }
        if self.operation != Operation::Pocket {
            return Ok(vec![corners(center).to_vec()]);
        }
        let intervals = (center.size().y / self.stepover).ceil();
        if intervals >= MAX_ROWS as f64 {
            return Err(CamError::WorkLimit);
        }
        let intervals = intervals as usize;
        let mut paths = Vec::new();
        for row in 0..=intervals {
            check_cancel(cancel)?;
            let y = if row == intervals {
                center.max.y
            } else {
                center.min.y + center.size().y * (row as f64 / intervals as f64)
            };
            let line = Shape::Line {
                a: Vec2::new(center.min.x, y),
                b: Vec2::new(center.max.x, y),
            };
            let mut blocked: Vec<[f64; 2]> = self
                .islands
                .iter()
                .filter_map(|island| island.excluded_x(line, y, self.tool_radius + 4.0 * TOL))
                .collect();
            blocked.sort_by(|a, b| a[0].total_cmp(&b[0]));
            let mut left = center.min.x;
            let mut spans = Vec::new();
            for [lo, hi] in blocked {
                if hi < left || lo > center.max.x {
                    continue;
                }
                let right = lo.min(center.max.x);
                if right - left > TOL {
                    spans.push([left, right]);
                }
                left = left.max(hi);
            }
            if center.max.x - left > TOL {
                spans.push([left, center.max.x]);
            }
            if row % 2 == 1 {
                spans.reverse();
            }
            for [a, b] in spans {
                let (a, b) = if row % 2 == 0 { (a, b) } else { (b, a) };
                paths.push(vec![Vec2::new(a, y), Vec2::new(b, y)]);
                if paths.len() > MAX_MOVES / 4 {
                    return Err(CamError::WorkLimit);
                }
            }
        }
        if paths.is_empty() {
            Err(CamError::NoPath)
        } else {
            Ok(paths)
        }
    }

    fn check_paths(
        &self,
        paths: &[Vec<Vec2>],
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), CamError> {
        let radius = self.tool_radius + TOL;
        for (path, points) in paths.iter().enumerate() {
            check_cancel(cancel)?;
            for pair in points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                for (i, island) in self.islands.iter().enumerate() {
                    if island.hits(a, b, radius) {
                        return Err(CamError::Collision {
                            obstacle: Obstacle::Island(i),
                            path,
                        });
                    }
                }
                for (i, fixture) in self.fixtures.iter().enumerate() {
                    if box_hits(fixture.footprint, a, b, radius) {
                        return Err(CamError::Collision {
                            obstacle: Obstacle::Fixture(i),
                            path,
                        });
                    }
                }
            }
        }
        Ok(())
    }

    /// Uses a rectangular grid. Distance to a union of swept centre segments
    /// is 1-Lipschitz: centre distance +/- half the cell diagonal classifies
    /// certainly removed and possibly removed cells. Other cells remain
    /// uncertain. The final depth repeats the same XY paths at each layer.
    fn estimate(
        &self,
        paths: &[Vec<Vec2>],
        cancel: &dyn Fn() -> bool,
    ) -> Result<StockEstimate, CamError> {
        let edges = paths.iter().map(|p| p.len() - 1).sum::<usize>();
        let [nx, ny] = self.grid;
        if nx * ny > MAX_GRID_WORK / edges {
            return Err(CamError::WorkLimit);
        }
        let segments: Vec<_> = paths
            .iter()
            .flat_map(|p| p.windows(2))
            .map(|p| Shape::Line { a: p[0], b: p[1] })
            .collect();
        let size = self.stock.size();
        let cell = Vec2::new(size.x / nx as f64, size.y / ny as f64);
        let half = cell.len() * 0.5;
        let mut definite = 0;
        let mut possible = 0;
        for y in 0..ny {
            for x in 0..nx {
                check_cancel(cancel)?;
                let p = self.stock.min
                    + Vec2::new((x as f64 + 0.5) * cell.x, (y as f64 + 0.5) * cell.y);
                let d = segments
                    .iter()
                    .map(|s| s.dist(p))
                    .fold(f64::INFINITY, f64::min);
                if d + half <= self.tool_radius - TOL {
                    definite += 1;
                }
                if d <= self.tool_radius + half + TOL {
                    possible += 1;
                }
            }
        }
        let initial = size.x * size.y * self.stock_thickness;
        let per_cell = cell.x * cell.y * self.depth;
        Ok(StockEstimate {
            remaining_min_mm3: (initial - possible as f64 * per_cell).max(0.0),
            remaining_max_mm3: (initial - definite as f64 * per_cell).max(0.0),
            cell_size_mm: cell,
        })
    }

    /// Generate only a geometric preview, after collision and budget checks.
    /// The starting point is the first path at clearance_z; no home move is
    /// implied. Traversals are exclusively at clearance_z.
    pub fn preview(&self, cancel: &dyn Fn() -> bool) -> Result<Preview, CamError> {
        check_cancel(cancel)?;
        let levels = self.validate()?;
        let paths = self.paths(cancel)?;
        let per_level = paths.iter().map(|p| p.len() + 2).sum::<usize>();
        if per_level > MAX_MOVES / levels {
            return Err(CamError::WorkLimit);
        }
        self.check_paths(&paths, cancel)?;
        let stock = self.estimate(&paths, cancel)?;
        let mut moves = Vec::with_capacity(per_level * levels);
        let mut position = paths[0][0].extend(self.clearance_z);
        for level in 1..=levels {
            let depth = if level == levels {
                self.depth
            } else {
                self.depth.min(level as f64 * self.stepdown)
            };
            for path in &paths {
                check_cancel(cancel)?;
                let start = path[0].extend(self.clearance_z);
                append(&mut moves, &mut position, start, MoveKind::Traverse);
                append(
                    &mut moves,
                    &mut position,
                    path[0].extend(-depth),
                    MoveKind::Plunge,
                );
                for p in &path[1..] {
                    append(&mut moves, &mut position, p.extend(-depth), MoveKind::Cut);
                }
                append(
                    &mut moves,
                    &mut position,
                    path[path.len() - 1].extend(self.clearance_z),
                    MoveKind::Retract,
                );
            }
        }
        Ok(Preview {
            moves,
            stock,
            machine_unverified: true,
        })
    }
}

fn append(moves: &mut Vec<Move>, position: &mut Vec3, to: Vec3, kind: MoveKind) {
    if *position != to {
        moves.push(Move {
            kind,
            from: *position,
            to,
        });
        *position = to;
    }
}
