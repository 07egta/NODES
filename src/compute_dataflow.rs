//! Shared CPU contract for dense, approximate GPU dataflow batches.
//! This is not yet wired into the desktop evaluator or persisted graph.
use std::ops::Range;
use std::sync::Arc;

pub const MAX_ITEMS: usize = 262_144;
pub const MAX_BRANCHES: usize = 262_144;
pub const PREVIEW_COORDINATE_LIMIT: f64 = 1024.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub path: Vec<u32>,
    pub items: Range<usize>,
}

/// Immutable packed layout; empty branches are retained. All components of a
/// decomposed point batch share the same layout, never a flattened replacement.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeLayout {
    branches: Vec<Branch>,
    len: usize,
}

impl TreeLayout {
    pub fn new(
        branches: impl IntoIterator<Item = (Vec<u32>, usize)>,
    ) -> Result<Self, &'static str> {
        let mut result: Vec<Branch> = Vec::new();
        let mut len = 0usize;
        for (path, count) in branches {
            if result.len() >= MAX_BRANCHES
                || path.is_empty()
                || path.len() > 32
                || path.iter().any(|&v| v > i32::MAX as u32)
            {
                return Err("invalid or excessive tree paths");
            }
            if result.last().is_some_and(|last| last.path >= path) {
                return Err("tree paths must be strictly increasing");
            }
            let end = len.checked_add(count).ok_or("item count overflow")?;
            if end > MAX_ITEMS {
                return Err("item count limit");
            }
            result.push(Branch {
                path,
                items: len..end,
            });
            len = end;
        }
        Ok(Self {
            branches: result,
            len,
        })
    }

    pub fn branches(&self) -> &[Branch] {
        &self.branches
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    ExactCad,
    ApproximatePreview,
}

#[derive(Debug)]
pub struct Batch {
    layout: Arc<TreeLayout>,
    points: Vec<[f64; 3]>,
}

impl Batch {
    pub fn new(layout: Arc<TreeLayout>, points: Vec<[f64; 3]>) -> Result<Self, &'static str> {
        if layout.len() != points.len() {
            return Err("point count does not match tree layout");
        }
        if points.iter().flatten().any(|x| !x.is_finite()) {
            return Err("non-finite input");
        }
        Ok(Self { layout, points })
    }

    pub fn layout(&self) -> &Arc<TreeLayout> {
        &self.layout
    }

    /// Deliberately conservative preview domain, not an exact CAD conversion.
    /// vec4 stride matches WGSL storage; padding is always zero. Callers must
    /// not treat GPU results as validated geometry merely because packing passed.
    pub fn pack_preview(&self, precision: Precision) -> Option<Vec<[f32; 4]>> {
        if precision == Precision::ExactCad
            || self.layout.is_empty()
            || self
                .points
                .iter()
                .flatten()
                .any(|x| x.abs() > PREVIEW_COORDINATE_LIMIT)
        {
            return None;
        }
        Some(
            self.points
                .iter()
                .map(|p| [p[0] as f32, p[1] as f32, p[2] as f32, 0.0])
                .collect(),
        )
    }

    pub fn cpu_reference(&self) -> Result<CpuOutputs, &'static str> {
        let mut out = CpuOutputs {
            layout: self.layout.clone(),
            x: Vec::with_capacity(self.points.len()),
            y: Vec::with_capacity(self.points.len()),
            z: Vec::with_capacity(self.points.len()),
            length: Vec::with_capacity(self.points.len()),
            doubled_length: Vec::with_capacity(self.points.len()),
        };
        for &[x, y, z] in &self.points {
            let length = x.hypot(y).hypot(z);
            let doubled = length * 2.0;
            if !doubled.is_finite() {
                return Err("non-finite CPU result");
            }
            out.x.push(x);
            out.y.push(y);
            out.z.push(z);
            out.length.push(length);
            out.doubled_length.push(doubled);
        }
        Ok(out)
    }
}

#[derive(Debug)]
pub struct CpuOutputs {
    pub layout: Arc<TreeLayout>,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub z: Vec<f64>,
    pub length: Vec<f64>,
    pub doubled_length: Vec<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multi_output_preserves_paths_and_empty_branches() {
        let layout = Arc::new(
            TreeLayout::new([(vec![0], 1), (vec![0, 2], 0), (vec![3], 2)]).unwrap(),
        );
        let batch = Batch::new(
            layout.clone(),
            vec![[3.0, 4.0, 0.0], [0.0, 0.0, -2.0], [-1.0, 0.0, 0.0]],
        )
        .unwrap();
        let out = batch.cpu_reference().unwrap();
        assert!(Arc::ptr_eq(&layout, &out.layout));
        assert_eq!(layout.branches()[1].items, 1..1);
        assert_eq!(out.x, [3.0, 0.0, -1.0]);
        assert_eq!(out.y, [4.0, 0.0, 0.0]);
        assert_eq!(out.z, [0.0, -2.0, 0.0]);
        assert_eq!(out.length, [5.0, 2.0, 1.0]);
        assert_eq!(out.doubled_length, [10.0, 4.0, 2.0]);
        assert_eq!(
            batch.pack_preview(Precision::ApproximatePreview).unwrap()[0],
            [3.0, 4.0, 0.0, 0.0]
        );
        assert!(batch.pack_preview(Precision::ExactCad).is_none());
    }

    #[test]
    fn malformed_or_excessive_layout_is_rejected() {
        assert!(TreeLayout::new([(vec![], 0)]).is_err());
        assert!(TreeLayout::new([(vec![1], 0), (vec![1], 0)]).is_err());
        assert!(TreeLayout::new([(vec![2], 0), (vec![1], 0)]).is_err());
        assert!(TreeLayout::new([(vec![0], MAX_ITEMS + 1)]).is_err());
        assert!(TreeLayout::new([(vec![0; 33], 1)]).is_err());
        assert!(TreeLayout::new([(vec![u32::MAX], 1)]).is_err());
    }

    #[test]
    fn exact_and_large_coordinates_keep_cpu_precision() {
        let layout = Arc::new(TreeLayout::new([(vec![0], 1)]).unwrap());
        let batch = Batch::new(layout.clone(), vec![[1e12 + 0.25, 0.0, 0.0]]).unwrap();
        assert!(batch.pack_preview(Precision::ApproximatePreview).is_none());
        assert_eq!(batch.cpu_reference().unwrap().x[0], 1e12 + 0.25);
        assert!(Batch::new(layout.clone(), vec![[f64::NAN, 0.0, 0.0]]).is_err());
        assert!(Batch::new(layout, vec![]).is_err());
    }

    #[test]
    fn empty_layout_does_not_require_gpu() {
        let layout = Arc::new(TreeLayout::new([(vec![0], 0)]).unwrap());
        let batch = Batch::new(layout, vec![]).unwrap();
        assert!(batch.pack_preview(Precision::ApproximatePreview).is_none());
        assert_eq!(batch.cpu_reference().unwrap().layout.branches().len(), 1);
    }
}
