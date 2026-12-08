//! Small bounded fixture format for the standalone field sampler -> desktop
//! CPU extractor handoff. Not a project codec, CAD exchange format or GPU receipt.
use std::io::{Read, Write};

const MAGIC: &[u8; 8] = b"NODESFG1";

pub struct Cube {
    pub extent: f64,
    pub resolution: usize,
    values: Vec<f64>,
}

pub fn side(extent: f64, resolution: usize) -> Result<usize, String> {
    if !extent.is_finite()
        || !(0.1..=1000.0).contains(&extent)
        || !(8..=64).contains(&resolution)
    {
        return Err("invalid mesher extent/resolution".into());
    }
    Ok(resolution + 2)
}

impl Cube {
    pub fn new(extent: f64, resolution: usize, values: Vec<f64>) -> Result<Self, String> {
        let side = side(extent, resolution)?;
        if values.len() != side.pow(3) {
            return Err("unexpected sample count".into());
        }
        let mut interior = false;
        for (i, &v) in values.iter().enumerate() {
            let [x, y, z] = [i % side, (i / side) % side, i / (side * side)];
            if !v.is_finite() || v.abs() > 1e100 {
                return Err("nonfinite or out-of-range field".into());
            }
            if [x, y, z].iter().any(|&j| j == 0 || j + 1 == side) && v <= 0.0 {
                return Err("field intersects exterior sample shell".into());
            }
            interior |= v < 0.0;
        }
        if !interior {
            return Err("no negative field samples".into());
        }
        Ok(Self {
            extent,
            resolution,
            values,
        })
    }

    pub fn at(&self, point: [f64; 3]) -> Result<f64, String> {
        let side = self.resolution + 2;
        let pitch = 2.0 * self.extent / self.resolution as f64;
        let mut indices = [0; 3];
        for (axis, coordinate) in point.into_iter().enumerate() {
            // The production Lattice::point_at uses (index - 0.5)*pitch.
            let index = ((coordinate + self.extent) / pitch + 0.5).round();
            let expected = -self.extent + (index - 0.5) * pitch;
            if !coordinate.is_finite()
                || index < 0.0
                || index >= side as f64
                || (coordinate - expected).abs() > 64.0 * f64::EPSILON * self.extent.max(1.0)
            {
                return Err("mesher requested an off-grid coordinate".into());
            }
            indices[axis] = index as usize;
        }
        let [x, y, z] = indices;
        Ok(self.values[x + side * (y + side * z)])
    }

    pub fn write(&self, mut writer: impl Write) -> std::io::Result<()> {
        writer.write_all(MAGIC)?;
        writer.write_all(&self.extent.to_le_bytes())?;
        writer.write_all(&(self.resolution as u32).to_le_bytes())?;
        for v in &self.values {
            writer.write_all(&v.to_le_bytes())?;
        }
        writer.flush()
    }

    pub fn read(mut reader: impl Read) -> Result<Self, String> {
        let mut bytes = [0u8; 8];
        reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        if &bytes != MAGIC {
            return Err("invalid sample fixture magic".into());
        }
        reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
        let extent = f64::from_le_bytes(bytes);
        let mut resolution_bytes = [0u8; 4];
        reader
            .read_exact(&mut resolution_bytes)
            .map_err(|e| e.to_string())?;
        let resolution = u32::from_le_bytes(resolution_bytes) as usize;
        let count = side(extent, resolution)?.pow(3);
        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|_| "field fixture exceeds host memory")?;
        for _ in 0..count {
            reader.read_exact(&mut bytes).map_err(|e| e.to_string())?;
            values.push(f64::from_le_bytes(bytes));
        }
        if reader.read(&mut bytes[..1]).map_err(|e| e.to_string())? != 0 {
            return Err("trailing bytes in sample fixture".into());
        }
        Self::new(extent, resolution, values)
    }
}
