// Negative control only. This file is compiled and run by run_sanitizer_probe.sh,
// never as part of the NODES application or the normal Cargo test targets.
#[inline(never)]
fn intentionally_leak() {
    let layout = std::alloc::Layout::from_size_align(64 * 1024, 8)
        .expect("valid leak fixture layout");
    let allocation = unsafe { std::alloc::alloc(layout) };
    if allocation.is_null() {
        std::alloc::handle_alloc_error(layout);
    }

    // The volatile write makes the allocation observable; it is deliberately
    // not deallocated and the pointer is discarded when this frame returns.
    unsafe {
        std::ptr::write_volatile(allocation, 0x5a);
    }
}

fn main() {
    // Intentional process-lifetime leak to prove the LSan runtime is active.
    intentionally_leak();
}
