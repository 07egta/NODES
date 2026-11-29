#[path = "../../../src/compute_dataflow.rs"]
pub mod contract;

#[cfg(feature = "gpu")]
pub mod gpu;

#[cfg(test)]
mod shader_tests {
    #[test]
    fn validate_wgsl_without_adapter() {
        for source in [
            include_str!("split.wgsl"),
            include_str!("double.wgsl"),
            include_str!("reduce.wgsl"),
        ] {
            let module = naga::front::wgsl::parse_str(source).expect("WGSL parse");
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .expect("portable WGSL validation");
        }
    }
}
