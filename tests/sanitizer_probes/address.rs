// Negative control only. This file is compiled and run by run_sanitizer_probe.sh,
// never as part of the NODES application or the normal Cargo test targets.
fn main() {
    let mut bytes = vec![0x41_u8; 16];
    let pointer = bytes.as_mut_ptr();

    // Intentional one-byte heap buffer overflow to prove the ASan runtime is active.
    unsafe {
        std::ptr::write_volatile(pointer.add(bytes.len()), 0x42);
    }

    std::hint::black_box(bytes);
}
