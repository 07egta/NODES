// Negative control only. Compiled by the ASan probe script on x86_64 Linux.
// This deliberately loads 16 bytes from an 8-byte stack allocation.
use std::arch::x86_64::{__m128i, _mm_loadu_si128};

fn main() {
    let bytes = [0x5a_u8; 8];

    // Intentional vector over-read to verify ASan instruments SIMD memory loads.
    let vector = unsafe { _mm_loadu_si128(bytes.as_ptr() as *const __m128i) };
    std::hint::black_box(vector);
}
