// Negative control only. This file is compiled and run by run_sanitizer_probe.sh,
// never as part of the NODES application or the normal Cargo test targets.
use std::sync::{Arc, Barrier};

static mut SHARED: u64 = 0;

fn main() {
    let barrier = Arc::new(Barrier::new(2));
    let address = std::ptr::addr_of_mut!(SHARED) as usize;
    let mut workers = Vec::new();

    for worker in 0..2_u64 {
        let barrier = Arc::clone(&barrier);
        workers.push(std::thread::spawn(move || {
            barrier.wait();
            let pointer = address as *mut u64;
            for value in 0..100_000_u64 {
                // Intentional unsynchronized writes to one global address.
                unsafe {
                    std::ptr::write_volatile(pointer, value.wrapping_add(worker));
                }
            }
        }));
    }

    for worker in workers {
        worker.join().expect("negative-control worker panicked");
    }
}
