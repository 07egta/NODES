//! Standalone CPU-only test harness for an exact-source CI receipt.
//! The same integration tests also run under the normal Cargo Check workflow.
extern crate self as nodes;

#[path = "../src/compute.rs"]
pub mod compute;
#[path = "../src/compute_policy.rs"]
pub mod compute_policy;
#[path = "../tests/compute_execution_selection.rs"]
mod execution_selection;
