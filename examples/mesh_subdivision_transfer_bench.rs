//! Same node-boundary benchmark on the baseline and candidate revisions.
//! Peak is additional requested live Rust heap, not process RSS.
use nodes::model::{Mesh, NodeKind, Value};
use nodes::nodes_shape::run_item;
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

struct TrackingAllocator;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn allocated(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(live, Relaxed);
}

// SAFETY: every allocation operation delegates to System with unchanged layout,
// pointer and size; counters are atomic and do not allocate.
unsafe impl GlobalAlloc for TrackingAllocator {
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
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, size) };
        if !next.is_null() {
            if size >= layout.size() {
                allocated(size - layout.size());
            } else {
                LIVE.fetch_sub(layout.size() - size, Relaxed);
            }
        }
        next
    }
}

#[global_allocator]
static ALLOCATOR: TrackingAllocator = TrackingAllocator;

fn grid(n: u32) -> Value {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for y in 0..=n {
        for x in 0..=n {
            vertices.push([f64::from(x), f64::from(y), 0.]);
        }
    }
    for y in 0..n {
        for x in 0..n {
            let a = y * (n + 1) + x;
            let b = a + 1;
            let c = a + n + 1;
            let d = c + 1;
            triangles.extend([[a, b, d], [a, d, c]]);
        }
    }
    Value::Mesh(Arc::new(Mesh {
        vertices,
        triangles,
    }))
}

fn digest(mesh: &Mesh) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for point in &mesh.vertices {
        for coordinate in point {
            hash = (hash ^ coordinate.to_bits()).wrapping_mul(0x100000001b3);
        }
    }
    for triangle in &mesh.triangles {
        for index in triangle {
            hash = (hash ^ u64::from(*index)).wrapping_mul(0x100000001b3);
        }
    }
    hash
}

fn sample(input: &Value, levels: u32, fanout: usize) -> (Duration, usize, (usize, usize, u64)) {
    let initial = LIVE.load(Relaxed);
    PEAK.store(initial, Relaxed);
    let start = Instant::now();
    let mut outputs = Vec::with_capacity(fanout);
    let levels = Value::Number(f64::from(levels));
    for _ in 0..fanout {
        let output =
            run_item(NodeKind::Subdivide, &[input, &levels], &|| false).expect("valid grid");
        let [Value::Mesh(mesh)] = output.as_slice() else {
            panic!("expected one mesh");
        };
        outputs.push(Arc::clone(mesh));
    }
    black_box(&outputs);
    let elapsed = start.elapsed();
    let peak = PEAK.load(Relaxed).saturating_sub(initial);
    let first = &outputs[0];
    let signature = (first.vertices.len(), first.triangles.len(), digest(first));
    for output in &outputs {
        assert_eq!(output.as_ref(), first.as_ref());
    }
    (elapsed, peak, signature)
}

fn main() {
    const SAMPLES: usize = 11;
    println!("n,levels,fanout,vertices,triangles,digest,p50_ms,p95_ms,peak_delta_bytes");
    let cases = [
        (32, 1, 1),
        (96, 1, 1),
        (192, 1, 1),
        (64, 2, 1),
        (350, 0, 8), // Retain eight outputs from the direct no-op boundary.
    ];
    for (n, levels, fanout) in cases {
        let input = grid(n);
        let (_, _, expected) = sample(&input, levels, fanout);
        let refined = (n as usize) << levels;
        assert_eq!(expected.0, (refined + 1) * (refined + 1));
        assert_eq!(expected.1, 2 * refined * refined);
        let mut times = Vec::with_capacity(SAMPLES);
        let mut peaks = Vec::with_capacity(SAMPLES);
        for _ in 0..SAMPLES {
            let (elapsed, peak, signature) = sample(&input, levels, fanout);
            assert_eq!(signature, expected);
            times.push(elapsed);
            peaks.push(peak);
        }
        times.sort_unstable();
        let p50 = times[SAMPLES / 2].as_secs_f64() * 1000.;
        let p95 = times[(SAMPLES * 95).div_ceil(100) - 1].as_secs_f64() * 1000.;
        let peak = peaks.into_iter().max().unwrap();
        let (vertices, triangles, hash) = expected;
        println!(
            "{n},{levels},{fanout},{vertices},{triangles},{hash:016x},{p50:.6},{p95:.6},{peak}"
        );
    }
}
