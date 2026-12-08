fn main() {
    let slot = std::mem::MaybeUninit::<u32>::uninit();

    // SAFETY: intentionally invalid fixture. Miri must reject reading this value.
    let value = unsafe { slot.assume_init() };
    std::hint::black_box(value);
}
