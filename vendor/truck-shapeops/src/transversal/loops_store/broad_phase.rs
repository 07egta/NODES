//! NODES: conservative face-level broad phase for the existing triangle-based seed search.
//! No surface evaluation or geometry approximation is added here. A face box encloses
//! all its polygon positions, hence also every triangle used by extract_interference.
//! Only separation beyond the existing Boolean tolerance is rejected. Touching,
//! zero-thickness and near-contact boxes stay candidates; the downstream triangle
//! search remains authoritative and is not modified.

const LEAF_SIZE: usize = 8;
const SMALL_PAIR_LIMIT: usize = 64;

pub(super) fn worth_indexing(left: usize, right: usize) -> bool {
    left.saturating_mul(right) > SMALL_PAIR_LIMIT
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Bounds {
    min: [f64; 3],
    max: [f64; 3],
}

impl Bounds {
    pub(super) fn from_points(points: impl IntoIterator<Item = [f64; 3]>) -> Option<Self> {
        let mut points = points.into_iter();
        let first = points.next()?;
        if !first.iter().all(|v| v.is_finite()) {
            return None;
        }
        let mut bounds = Self { min: first, max: first };
        for point in points {
            if !point.iter().all(|v| v.is_finite()) {
                return None;
            }
            bounds = bounds.union(Self { min: point, max: point });
        }
        Some(bounds)
    }

    // Round outward so a gap at the tolerance boundary cannot be lost to rounding.
    // Only query bounds are padded; the finite indexed boxes are left unchanged.
    fn padded(self, tol: f64) -> Self {
        if tol == 0.0 {
            return self;
        }
        Self { min: self.min.map(|v| (v - tol).next_down()), max: self.max.map(|v| (v + tol).next_up()) }
    }

    fn union(self, other: Self) -> Self {
        Self { min: std::array::from_fn(|i| self.min[i].min(other.min[i])), max: std::array::from_fn(|i| self.max[i].max(other.max[i])) }
    }

    fn overlaps(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] <= other.max[i] && other.min[i] <= self.max[i])
    }

    fn contains(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] <= other.min[i] && other.max[i] <= self.max[i])
    }

    fn axis(self) -> usize {
        let mut axis = 0;
        for i in 1..3 {
            if self.max[i] - self.min[i] > self.max[axis] - self.min[axis] {
                axis = i;
            }
        }
        axis
    }

    fn center(self, axis: usize) -> f64 {
        // Avoid overflowing when the endpoints are near f64::MAX.
        self.min[axis] * 0.5 + self.max[axis] * 0.5
    }
}

#[derive(Debug)]
struct Node {
    bounds: Bounds,
    start: usize,
    end: usize,
    children: Option<[usize; 2]>,
}

#[derive(Debug)]
struct Index {
    boxes: Vec<Bounds>,
    order: Vec<usize>,
    nodes: Vec<Node>,
}

impl Index {
    // Called only with a nonempty set of finite boxes. A median split bounds the
    // recursion depth even for equal centers, long thin faces and identical boxes.
    fn new(boxes: Vec<Bounds>) -> Self {
        let mut order: Vec<_> = (0..boxes.len()).collect();
        let mut nodes = Vec::new();
        Self::build(&boxes, &mut order, 0, &mut nodes);
        Self { boxes, order, nodes }
    }

    fn build(boxes: &[Bounds], order: &mut [usize], start: usize, nodes: &mut Vec<Node>) -> usize {
        let mut bounds = boxes[order[0]];
        for &id in &order[1..] {
            bounds = bounds.union(boxes[id]);
        }
        let here = nodes.len();
        nodes.push(Node { bounds, start, end: start + order.len(), children: None });
        if order.len() > LEAF_SIZE {
            let axis = bounds.axis();
            let mid = order.len() / 2;
            order.select_nth_unstable_by(mid, |a, b| boxes[*a].center(axis).total_cmp(&boxes[*b].center(axis)).then_with(|| a.cmp(b)));
            let (left, right) = order.split_at_mut(mid);
            let l = Self::build(boxes, left, start, nodes);
            let r = Self::build(boxes, right, start + mid, nodes);
            nodes[here].children = Some([l, r]);
        }
        here
    }

    fn query(&self, at: usize, bounds: Bounds, out: &mut Vec<usize>) {
        let node = &self.nodes[at];
        if !bounds.overlaps(node.bounds) {
            return;
        }
        if bounds.contains(node.bounds) {
            out.extend_from_slice(&self.order[node.start..node.end]);
        } else if let Some([l, r]) = node.children {
            self.query(l, bounds, out);
            self.query(r, bounds, out);
        } else {
            out.extend(self.order[node.start..node.end].iter().copied().filter(|&id| bounds.overlaps(self.boxes[id])));
        }
    }
}

// One row at a time: worst-case candidate memory is linear, not left * right.
// The previous nested loop processes pairs lexicographically. Sorting each row
// restores that order, regardless of the tree partition or traversal order.
#[derive(Debug)]
pub(super) struct CandidateRows {
    all: Vec<usize>,
    left: Vec<Bounds>,
    index: Option<Index>,
    disjoint: bool,
    scratch: Vec<usize>,
}

impl CandidateRows {
    pub(super) fn all(right: usize) -> Self {
        Self { all: (0..right).collect(), left: Vec::new(), index: None, disjoint: false, scratch: Vec::new() }
    }

    pub(super) fn new(left: Vec<Option<Bounds>>, right: Vec<Option<Bounds>>, tol: f64) -> Self {
        let mut rows = Self::all(right.len());
        if !worth_indexing(left.len(), right.len()) || !tol.is_finite() || tol < 0.0 {
            return rows;
        }
        // A missing, empty or non-finite mesh must not hide a legacy error or
        // change the behavior of malformed input. Fall back for the whole pair.
        let (Some(mut left), Some(right)) = (left.into_iter().collect::<Option<Vec<_>>>(), right.into_iter().collect::<Option<Vec<_>>>()) else {
            return rows;
        };
        for bounds in &mut left {
            *bounds = bounds.padded(tol);
        }
        if let (Some(a), Some(b)) = (left.iter().copied().reduce(Bounds::union), right.iter().copied().reduce(Bounds::union)) {
            if !a.overlaps(b) {
                rows.disjoint = true;
            } else {
                rows.left = left;
                rows.index = Some(Index::new(right));
            }
        }
        rows
    }

    pub(super) fn row(&mut self, i: usize) -> &[usize] {
        if self.disjoint {
            return &[];
        }
        let Some(index) = &self.index else {
            return &self.all;
        };
        let bounds = self.left[i];
        if bounds.contains(index.nodes[0].bounds) {
            return &self.all;
        }
        self.scratch.clear();
        index.query(0, bounds, &mut self.scratch);
        self.scratch.sort_unstable();
        &self.scratch
    }
}
