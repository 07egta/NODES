//! Data-only affine preset for the existing, fixed WGSL batch kernel.
//! Never concatenate user text into WGSL. This is not an arbitrary-code sandbox.

use nodes_gpu_compute::{Operation, Packed, Reference};

pub const MAX_PRESET_BYTES: usize = 256;
const MAX_COEFFICIENT: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preset {
    pub rows: [[f32; 4]; 3],
}

impl Default for Preset {
    fn default() -> Self {
        Self {
            rows: [
                [0.0, -1.0, 0.0, 3.0],
                [1.0, 0.0, 0.0, -2.0],
                [0.0, 0.0, 0.5, 4.0],
            ],
        }
    }
}

impl Preset {
    /// Only explicitly approved finite decimal coefficients; no identifiers,
    /// shader declarations, loops, resource bindings, or file paths.
    pub fn parse(source: &str, approved: bool) -> Result<Self, &'static str> {
        if !approved {
            return Err("user preset requires explicit approval");
        }
        if source.len() > MAX_PRESET_BYTES
            || !source.bytes().all(|b| {
                b.is_ascii_digit() || matches!(b, b' ' | b',' | b'.' | b'+' | b'-' | b'e' | b'E')
            })
        {
            return Err("invalid or oversized preset text");
        }
        let mut rows = [[0.0; 4]; 3];
        let mut fields = source.split(',');
        for coefficient in rows.iter_mut().flatten() {
            let field = fields.next().ok_or("expected exactly 12 coefficients")?;
            let value = field.trim().parse::<f32>().map_err(|_| "invalid coefficient")?;
            if !value.is_finite() || value.abs() > MAX_COEFFICIENT {
                return Err("coefficient outside finite [-16, 16] range");
            }
            *coefficient = value;
        }
        if fields.next().is_some() {
            return Err("expected exactly 12 coefficients");
        }
        Ok(Self { rows })
    }

    pub fn operation(self) -> Operation {
        Operation::Affine(self.rows)
    }

    /// Independent scalar check of the published result, outside measured time.
    pub fn audit(self, input: &[Packed], output: &[Reference]) -> Result<f64, &'static str> {
        if input.len() != output.len() {
            return Err("unexpected output length");
        }
        let mut max_error = 0.0_f64;
        for (point, result) in input.iter().zip(output) {
            for (row, actual) in self.rows.iter().zip(result) {
                let expected = f64::from(row[0]) * f64::from(point[0])
                    + f64::from(row[1]) * f64::from(point[1])
                    + f64::from(row[2]) * f64::from(point[2])
                    + f64::from(row[3]);
                let error = (*actual - expected).abs();
                if !expected.is_finite() || !actual.is_finite() || error > 2e-4 + 1e-5 * expected.abs() {
                    return Err("independent affine oracle mismatch");
                }
                max_error = max_error.max(error);
            }
            if result[3] != 0.0 {
                return Err("unexpected output padding");
            }
        }
        Ok(max_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: &str = "1,0,0,0,0,1,0,0,0,0,1,0";

    #[test]
    fn approval_is_required_even_for_valid_data() {
        assert!(Preset::parse(IDENTITY, false).is_err());
        assert!(Preset::parse(IDENTITY, true).is_ok());
        assert!(Preset::parse("-16,0,0,0,0,1e0,0,0,0,0,+16,0", true).is_ok());
    }

    #[test]
    fn rejects_shader_code_malformed_nonfinite_and_excessive_presets() {
        for text in [
            "",
            "1,2",
            "1,0,0,0,0,1,0,0,0,0,1,0,1",
            "1,0,0,0,0,1,0,0,0,0,1,",
            "NaN,0,0,0,0,1,0,0,0,0,1,0",
            "1e999,0,0,0,0,1,0,0,0,0,1,0",
            "17,0,0,0,0,1,0,0,0,0,1,0",
            "1,0,0,0,0,1,0,0,0,0,1,0\n",
            "@compute @workgroup_size(64) fn main() { loop {} }",
            "../shader.wgsl",
        ] {
            assert!(Preset::parse(text, true).is_err(), "{text}");
        }
        assert!(Preset::parse(&" ".repeat(MAX_PRESET_BYTES + 1), true).is_err());
    }

    #[test]
    fn finite_coefficients_and_independent_oracle() {
        let preset = Preset::parse("0,-1,0,3,1,0,0,-2,0,0,0.5,4", true).unwrap();
        assert_eq!(preset, Preset::default());
        let input = [[2.0, 5.0, -4.0, 99.0]];
        assert_eq!(preset.audit(&input, &[[-2.0, 0.0, 2.0, 0.0]]), Ok(0.0));
        assert!(preset.audit(&input, &[]).is_err());
        assert!(preset.audit(&input, &[[-2.0, 0.0, 2.0, 1.0]]).is_err());
        assert!(preset.audit(&input, &[[-2.0, 0.0, 3.0, 0.0]]).is_err());
        assert!(preset.audit(&input, &[[f64::NAN, 0.0, 2.0, 0.0]]).is_err());
        assert!(preset.audit(&[[f32::NAN, 5.0, -4.0, 0.0]], &[[-2.0, 0.0, 2.0, 0.0]]).is_err());
    }
}
