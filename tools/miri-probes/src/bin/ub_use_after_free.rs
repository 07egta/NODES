fn main() {
    let raw = Box::into_raw(Box::new(7_u32));

    // SAFETY: intentionally invalid fixture. The allocation is freed before read.
    unsafe {
        drop(Box::from_raw(raw));
        std::hint::black_box(std::ptr::read(raw));
    }
}
