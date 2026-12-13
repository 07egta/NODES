//! Experimental, fail-closed WGSL expression and adapter admission.
//! Pure Rust: no driver, shader parser, device or project execution.
pub const MAX_SOURCE: usize = 256;
pub const MAX_OPERATIONS: usize = 16;
pub const MAX_DEPTH: usize = 8;
pub const MAX_COUNT: u32 = 262_144;
pub const WORKGROUP: u32 = 64;
pub const BUDGET: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    Untrusted,
    SourceLimit,
    Syntax,
    Complexity,
    Constant,
    Count,
    ResourceLimit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub count: u32,
    pub groups: u32,
    pub binding_bytes: u64,
    pub logical_bytes: u64,
}

impl Plan {
    pub fn new(count: u64, budget: u64) -> Result<Self, Rejection> {
        if count == 0 || count > u64::from(MAX_COUNT) {
            return Err(Rejection::Count);
        }
        let count = count as u32;
        let binding_bytes = u64::from(count) * 4;
        // Three equal-sized storage buffers and one readback buffer.
        let logical_bytes = binding_bytes * 4;
        if logical_bytes > budget.min(BUDGET) {
            return Err(Rejection::ResourceLimit);
        }
        Ok(Self {
            count,
            groups: count.div_ceil(WORKGROUP),
            binding_bytes,
            logical_bytes,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceClass {
    Integrated,
    Discrete,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeBackend {
    Dx12,
    Vulkan,
    Unsupported,
}

#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub vendor: u32,
    pub arc_name_hint: bool,
    pub class: DeviceClass,
    pub backend: NativeBackend,
    pub compute: bool,
    pub max_buffer: u64,
    pub max_storage_binding: u64,
    pub max_groups: u32,
    pub max_group_x: u32,
    pub max_group_y: u32,
    pub max_group_z: u32,
    pub max_invocations: u32,
    pub max_storage_buffers: u32,
    pub max_bind_groups: u32,
    pub max_bindings: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterVeto {
    DeviceClass,
    Backend,
    Compute,
    BufferSize,
    StorageBinding,
    Dispatch,
    WorkgroupDimensions,
    WorkgroupInvocations,
    StorageBindings,
    BindGroup,
}

/// PCI identity must also be checked; this only recognizes a name token.
pub fn arc_name_hint(name: &str) -> bool {
    name.split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|part| part.eq_ignore_ascii_case("arc"))
}

impl Candidate {
    /// Capability vetoes always precede vendor preference. An Arc name is only
    /// a hint, not evidence that the adapter is physical or has been exercised.
    pub fn rank(self, plan: Plan, windows: bool) -> Result<(u8, u8), AdapterVeto> {
        if self.class == DeviceClass::Unsupported {
            return Err(AdapterVeto::DeviceClass);
        }
        if self.backend == NativeBackend::Unsupported {
            return Err(AdapterVeto::Backend);
        }
        if !self.compute {
            return Err(AdapterVeto::Compute);
        }
        if self.max_buffer < plan.binding_bytes {
            return Err(AdapterVeto::BufferSize);
        }
        if self.max_storage_binding < plan.binding_bytes {
            return Err(AdapterVeto::StorageBinding);
        }
        if self.max_groups < plan.groups {
            return Err(AdapterVeto::Dispatch);
        }
        if self.max_group_x < WORKGROUP || self.max_group_y == 0 || self.max_group_z == 0 {
            return Err(AdapterVeto::WorkgroupDimensions);
        }
        if self.max_invocations < WORKGROUP {
            return Err(AdapterVeto::WorkgroupInvocations);
        }
        if self.max_storage_buffers < 3 {
            return Err(AdapterVeto::StorageBindings);
        }
        if self.max_bind_groups == 0 || self.max_bindings < 3 {
            return Err(AdapterVeto::BindGroup);
        }
        let intel = self.vendor == 0x8086;
        let device = match (windows && intel && self.arc_name_hint, intel, self.class) {
            (true, _, DeviceClass::Integrated) => 0,
            (true, _, DeviceClass::Discrete) => 1,
            (_, true, DeviceClass::Integrated) => 2,
            (_, _, DeviceClass::Integrated) => 3,
            (_, _, DeviceClass::Discrete) => 4,
            _ => return Err(AdapterVeto::DeviceClass),
        };
        let backend = match self.backend {
            NativeBackend::Dx12 if windows => 0,
            NativeBackend::Vulkan if !windows => 0,
            _ => 1,
        };
        Ok((device, backend))
    }
}

/// Only a single expression is accepted, never a user-supplied WGSL module.
/// The private canonical string consists solely of reconstructed tokens.
#[derive(Debug)]
pub struct Expression(String);

impl Expression {
    pub fn parse(source: &str, explicit_approval: bool) -> Result<Self, Rejection> {
        if !explicit_approval {
            return Err(Rejection::Untrusted);
        }
        if source.len() > MAX_SOURCE || !source.is_ascii() {
            return Err(Rejection::SourceLimit);
        }
        let mut parser = Parser {
            source: source.as_bytes(),
            pos: 0,
            operations: 0,
        };
        let canonical = parser.sum(0)?;
        if parser.peek().is_some() {
            return Err(Rejection::Syntax);
        }
        Ok(Self(canonical))
    }

    /// Fixed, guarded ABI. No user-controlled declarations, indexing, calls,
    /// control flow, resource bindings or workgroup size reach Naga.
    pub fn shader(&self) -> String {
        format!(
            "@group(0) @binding(0) var<storage, read> lhs_values: array<f32>;\n\
             @group(0) @binding(1) var<storage, read> rhs_values: array<f32>;\n\
             @group(0) @binding(2) var<storage, read_write> dst_values: array<f32>;\n\
             @compute @workgroup_size(64)\n\
             fn compute_main(@builtin(global_invocation_id) id: vec3<u32>) {{\n\
             let i = id.x;\n\
             if (i >= arrayLength(&dst_values) || i >= arrayLength(&lhs_values) || i >= arrayLength(&rhs_values)) {{ return; }}\n\
             let a = lhs_values[i];\n\
             let b = rhs_values[i];\n\
             dst_values[i] = {};\n\
             }}\n",
            self.0
        )
    }
}

struct Parser<'a> {
    source: &'a [u8],
    pos: usize,
    operations: usize,
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<u8> {
        while self.source.get(self.pos).is_some_and(u8::is_ascii_whitespace) {
            self.pos += 1;
        }
        self.source.get(self.pos).copied()
    }

    fn combine(&mut self, lhs: String, op: u8, rhs: String) -> Result<String, Rejection> {
        self.operations += 1;
        if self.operations > MAX_OPERATIONS {
            return Err(Rejection::Complexity);
        }
        Ok(format!("({lhs} {} {rhs})", char::from(op)))
    }

    fn sum(&mut self, depth: usize) -> Result<String, Rejection> {
        let mut lhs = self.product(depth)?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.pos += 1;
            let rhs = self.product(depth)?;
            lhs = self.combine(lhs, op, rhs)?;
        }
        Ok(lhs)
    }

    fn product(&mut self, depth: usize) -> Result<String, Rejection> {
        let mut lhs = self.atom(depth)?;
        while self.peek() == Some(b'*') {
            self.pos += 1;
            let rhs = self.atom(depth)?;
            lhs = self.combine(lhs, b'*', rhs)?;
        }
        Ok(lhs)
    }

    fn atom(&mut self, depth: usize) -> Result<String, Rejection> {
        match self.peek() {
            Some(b'(') => {
                if depth >= MAX_DEPTH {
                    return Err(Rejection::Complexity);
                }
                self.pos += 1;
                let result = self.sum(depth + 1)?;
                if self.peek() != Some(b')') {
                    return Err(Rejection::Syntax);
                }
                self.pos += 1;
                Ok(result)
            }
            Some(symbol @ (b'a' | b'b')) => {
                self.pos += 1;
                Ok(char::from(symbol).to_string())
            }
            Some(b'0'..=b'9') => self.number(),
            _ => Err(Rejection::Syntax),
        }
    }

    fn number(&mut self) -> Result<String, Rejection> {
        let start = self.pos;
        while self.source.get(self.pos).is_some_and(u8::is_ascii_digit) {
            self.pos += 1;
        }
        if self.source.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            let fraction = self.pos;
            while self.source.get(self.pos).is_some_and(u8::is_ascii_digit) {
                self.pos += 1;
            }
            if self.pos == fraction {
                return Err(Rejection::Constant);
            }
        }
        if self.pos - start > 8 {
            return Err(Rejection::Constant);
        }
        let token = std::str::from_utf8(&self.source[start..self.pos])
            .map_err(|_| Rejection::Constant)?;
        // Check the decimal mathematical value before f32 rounding.
        let value: f64 = token.parse().map_err(|_| Rejection::Constant)?;
        if !(0.0..=1.0).contains(&value) {
            return Err(Rejection::Constant);
        }
        // Reconstruct a decimal f32 literal; do not copy user source.
        Ok(format!("{:.7}f", value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate() -> Candidate {
        Candidate {
            vendor: 0x8086,
            arc_name_hint: true,
            class: DeviceClass::Integrated,
            backend: NativeBackend::Dx12,
            compute: true,
            max_buffer: 1_048_576,
            max_storage_binding: 1_048_576,
            max_groups: 4096,
            max_group_x: 64,
            max_group_y: 1,
            max_group_z: 1,
            max_invocations: 64,
            max_storage_buffers: 3,
            max_bind_groups: 1,
            max_bindings: 3,
        }
    }

    #[test]
    fn counts_dispatch_and_budget_boundaries() {
        for (count, groups) in [(1, 1), (63, 1), (64, 1), (65, 2), (262_144, 4096)] {
            let plan = Plan::new(count, BUDGET).unwrap();
            assert_eq!(plan.groups, groups);
            assert_eq!(plan.logical_bytes, count * 16);
            assert_eq!(Plan::new(count, count * 16), Ok(plan));
            assert_eq!(
                Plan::new(count, count * 16 - 1),
                Err(Rejection::ResourceLimit)
            );
        }
        for count in [0, u64::from(MAX_COUNT) + 1, u64::MAX] {
            assert_eq!(Plan::new(count, u64::MAX), Err(Rejection::Count));
        }
    }

    #[test]
    fn intel_arc_preference_never_bypasses_limits() {
        let plan = Plan::new(u64::from(MAX_COUNT), BUDGET).unwrap();
        let arc = candidate();
        let other = Candidate {
            vendor: 0x1002,
            arc_name_hint: false,
            backend: NativeBackend::Vulkan,
            ..arc
        };
        let discrete = Candidate {
            class: DeviceClass::Discrete,
            ..other
        };
        assert!(arc.rank(plan, true).unwrap() < other.rank(plan, true).unwrap());
        assert!(other.rank(plan, true).unwrap() < discrete.rank(plan, true).unwrap());
        let spoofed = Candidate {
            arc_name_hint: true,
            ..other
        };
        assert_eq!(spoofed.rank(plan, true), other.rank(plan, true));
        let vulkan_arc = Candidate {
            backend: NativeBackend::Vulkan,
            ..arc
        };
        assert!(arc.rank(plan, true).unwrap() < vulkan_arc.rank(plan, true).unwrap());
        assert!(vulkan_arc.rank(plan, false).unwrap() < arc.rank(plan, false).unwrap());
        for (bad, expected) in [
            (Candidate { compute: false, ..arc }, AdapterVeto::Compute),
            (Candidate { class: DeviceClass::Unsupported, ..arc }, AdapterVeto::DeviceClass),
            (Candidate { backend: NativeBackend::Unsupported, ..arc }, AdapterVeto::Backend),
            (Candidate { max_buffer: plan.binding_bytes - 1, ..arc }, AdapterVeto::BufferSize),
            (Candidate { max_storage_binding: plan.binding_bytes - 1, ..arc }, AdapterVeto::StorageBinding),
            (Candidate { max_groups: plan.groups - 1, ..arc }, AdapterVeto::Dispatch),
            (Candidate { max_group_x: 63, ..arc }, AdapterVeto::WorkgroupDimensions),
            (Candidate { max_group_y: 0, ..arc }, AdapterVeto::WorkgroupDimensions),
            (Candidate { max_group_z: 0, ..arc }, AdapterVeto::WorkgroupDimensions),
            (Candidate { max_invocations: 63, ..arc }, AdapterVeto::WorkgroupInvocations),
            (Candidate { max_storage_buffers: 2, ..arc }, AdapterVeto::StorageBindings),
            (Candidate { max_bind_groups: 0, ..arc }, AdapterVeto::BindGroup),
            (Candidate { max_bindings: 2, ..arc }, AdapterVeto::BindGroup),
        ] {
            assert_eq!(bad.rank(plan, true), Err(expected));
        }
    }

    #[test]
    fn arc_name_is_a_token_not_a_substring() {
        for name in ["Intel(R) Arc(TM) Graphics", "Intel ARC A770", "Arc"] {
            assert!(arc_name_hint(name));
        }
        for name in ["Intel architecture", "search", "Arcadia", "", "Ａｒｃ"] {
            assert!(!arc_name_hint(name));
        }
    }

    #[test]
    fn every_admitted_count_has_an_exact_bounded_plan() {
        for count in 1..=u64::from(MAX_COUNT) {
            let plan = Plan::new(count, count * 16).unwrap();
            assert_eq!(plan.binding_bytes, count * 4);
            assert_eq!(plan.logical_bytes, count * 16);
            assert!(u64::from(plan.groups) * u64::from(WORKGROUP) >= count);
            assert!(u64::from(plan.groups - 1) * u64::from(WORKGROUP) < count);
            assert_eq!(Plan::new(count, count * 16 - 1), Err(Rejection::ResourceLimit));
        }
    }

    #[test]
    fn precedence_and_canonical_shader() {
        let expr = Expression::parse(" a + b * 0.25 - (a - b) ", true).unwrap();
        assert_eq!(expr.0, "((a + (b * 0.2500000f)) - (a - b))");
        let shader = expr.shader();
        assert!(shader.contains("@workgroup_size(64)"));
        assert!(shader.contains("i >= arrayLength(&dst_values)"));
        assert!(shader.contains("i >= arrayLength(&lhs_values)"));
        assert!(shader.contains("i >= arrayLength(&rhs_values)"));
        assert!(shader.contains("dst_values[i] = ((a + (b * 0.2500000f)) - (a - b));"));
        assert_eq!(Expression::parse("a", false).unwrap_err(), Rejection::Untrusted);
    }

    #[test]
    fn reject_raw_shader_and_non_whitelisted_tokens() {
        for source in [
            "", "a;", "a/b", "a[0]", "a.b", "a++b", "a**b", "-a", "a(b)",
            "sin(a)", "loop {}", "while true {}", "@compute", "var<storage>",
            "a // comment", "a /* comment */", "a + nan", "a + 1e0",
            "a + 1u", "a + 1.000001", "a + 2", "a + 0.", "a + .1",
            "a + 0.00000001", "a + b )", "(a + b", "aa", "a b",
            "a + １", "a\0", "a; dst_values[0] = b",
        ] {
            assert!(Expression::parse(source, true).is_err(), "{source:?}");
        }
        let max_ops = format!("a{}", "+b".repeat(MAX_OPERATIONS));
        assert!(Expression::parse(&max_ops, true).is_ok());
        assert_eq!(
            Expression::parse(&(max_ops + "+b"), true).unwrap_err(),
            Rejection::Complexity
        );
        let nested = |n| format!("{}a{}", "(".repeat(n), ")".repeat(n));
        assert!(Expression::parse(&nested(MAX_DEPTH), true).is_ok());
        assert_eq!(
            Expression::parse(&nested(MAX_DEPTH + 1), true).unwrap_err(),
            Rejection::Complexity
        );
        let exact = format!("a{}", " ".repeat(MAX_SOURCE - 1));
        assert!(Expression::parse(&exact, true).is_ok());
        assert_eq!(
            Expression::parse(&(exact + " "), true).unwrap_err(),
            Rejection::SourceLimit
        );
    }

    #[test]
    fn bounded_host_preflight_timing_fixture() {
        use std::{hint::black_box, time::Instant};
        let source = format!("a{}", "+b".repeat(MAX_OPERATIONS));
        let rejected = source.clone() + "+b";
        for sample in 0..5 {
            let start = Instant::now();
            for _ in 0..1000 {
                let shader = Expression::parse(black_box(&source), true).unwrap().shader();
                black_box(shader);
                assert!(Expression::parse(black_box(&rejected), true).is_err());
            }
            println!("host_preflight sample={sample} pairs=1000 wall_ns={}", start.elapsed().as_nanos());
        }
    }
}
