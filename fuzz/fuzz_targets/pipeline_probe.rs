#![no_main]

// Test-only negative control, deliberately excluded from production campaigns.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    assert_ne!(data, b"nodes-fuzz-probe", "intentional fuzz pipeline probe");
});
