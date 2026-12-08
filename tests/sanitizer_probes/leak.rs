// Negative control only. This file is compiled and run by run_sanitizer_probe.sh,
// never as part of the NODES application or the normal Cargo test targets.
#[inline(never)]
fn intentionally_leak() {
    let allocation = Box::new([0x5a_u8; 64 * 1024]);
    std::hint::black_box(allocation.as_ptr());
    std::mem::forget(allocation);
}

fn main() {
    // Intentional process-lifetime leak to prove the LSan runtime is active.
    intentionally_leak();
}
