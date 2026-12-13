//! Exact-head point-cloud plane-deviation performance fixture.
//! Copy this unchanged to the baseline checkout; no private kernel API required.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use nodes::point_cloud::{Point, fit_plane, plane_deviations};
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

struct Counting;
static TRACK: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicUsize = AtomicUsize::new(0);
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn allocated(size: usize) {
    if TRACK.load(Relaxed) {
        CALLS.fetch_add(1, Relaxed);
        let live = LIVE.fetch_add(size, Relaxed) + size;
        PEAK.fetch_max(live, Relaxed);
    }
}

fn freed(size: usize) {
    if TRACK.load(Relaxed) {
        LIVE.fetch_sub(size, Relaxed);
    }
}

// SAFETY: forward each operation to System with exactly the original contract.
// Counters are allocation-free, and tracking surrounds only the synchronous call.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            allocated(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            allocated(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        freed(layout.size());
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let ptr = unsafe { System.realloc(ptr, layout, size) };
        if !ptr.is_null() {
            freed(layout.size());
            allocated(size);
        }
        ptr
    }
}

#[cfg(target_os = "linux")]
fn peak_rss_bytes() -> Option<usize> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let value = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?;
    value
        .split_whitespace()
        .next()?
        .parse::<usize>()
        .ok()?
        .checked_mul(1024)
}

#[cfg(windows)]
fn peak_rss_bytes() -> Option<usize> {
    use std::ffi::c_void;
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        #[link_name = "GetCurrentProcess"]
        fn get_current_process() -> *mut c_void;
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        #[link_name = "GetProcessMemoryInfo"]
        fn get_process_memory_info(process: *mut c_void, counters: *mut Counters, cb: u32) -> i32;
    }
    let cb = u32::try_from(std::mem::size_of::<Counters>()).ok()?;
    let mut counters = Counters {
        cb,
        ..Counters::default()
    };
    // SAFETY: the process pseudo-handle belongs to this process, and the
    // correctly sized repr(C) output is valid for the duration of the call.
    let ok = unsafe { get_process_memory_info(get_current_process(), &mut counters, cb) };
    (ok != 0).then_some(counters.peak_working_set_size)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn peak_rss_bytes() -> Option<usize> {
    None
}

fn assert_bits(actual: &[f64], expected: &[f64]) -> u64 {
    assert_eq!(actual.len(), expected.len());
    let mut hash = 0xcbf29ce484222325_u64;
    for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(a.to_bits(), b.to_bits(), "point {i}");
        hash = (hash ^ a.to_bits()).wrapping_mul(0x100000001b3);
    }
    hash
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .expect("point count")
        .parse()
        .expect("integer point count");
    assert!((3..=1_000_000).contains(&n));
    let points: Vec<Point> = (0..n)
        .map(|i| {
            [
                (i % 997) as f64 * 0.13,
                (i % 103) as f64 * -0.07,
                (i % 59) as f64 * 0.11,
            ]
        })
        .collect();
    let plane = fit_plane(&points, &|| false).unwrap();
    let expected: Vec<_> = points
        .iter()
        .map(|p| {
            (0..3)
                .map(|j| (p[j] - plane.origin[j]) * plane.normal[j])
                .sum::<f64>()
                .abs()
        })
        .collect();

    // Whole public path, including fit, validation, output and packing.
    let start = Instant::now();
    let actual = plane_deviations(black_box(&points), &|| false).unwrap();
    let elapsed_ms = start.elapsed().as_secs_f64() * 1e3;
    let hash = assert_bits(&actual, &expected);
    drop(actual);

    // Separate allocation pass to keep counter updates out of the timed pass.
    TRACK.store(true, Relaxed);
    let measured = plane_deviations(&points, &|| false);
    TRACK.store(false, Relaxed);
    let measured = measured.unwrap();
    assert_eq!(assert_bits(&measured, &expected), hash);
    assert_eq!(
        LIVE.load(Relaxed),
        measured.capacity() * std::mem::size_of::<f64>()
    );
    let peak_rss = peak_rss_bytes();

    #[cfg(target_arch = "x86_64")]
    let avx2 = std::arch::is_x86_feature_detected!("avx2");
    #[cfg(not(target_arch = "x86_64"))]
    let avx2 = false;

    println!(
        "{}",
        serde_json::json!({
            "points": n,
            "elapsed_ms": elapsed_ms,
            "checksum": format!("{hash:016x}"),
            "allocation_calls": CALLS.load(Relaxed),
            "peak_requested_live_bytes": PEAK.load(Relaxed),
            "process_peak_rss_bytes": peak_rss,
            "avx2": avx2,
        })
    );
}
