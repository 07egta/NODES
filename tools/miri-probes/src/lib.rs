#![forbid(unsafe_op_in_unsafe_fn)]

// Compile the production CPU reference/accelerator contract without pulling in
// the desktop crate, wgpu, platform FFI, or any additional dependency.
#[path = "../../../src/compute.rs"]
pub mod compute;

#[cfg(test)]
mod miri_tests {
    use super::compute;
    use std::mem::MaybeUninit;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    struct MockAccelerator {
        output: Vec<compute::Vector>,
        calls: usize,
    }

    impl compute::VectorAccelerator for MockAccelerator {
        fn add(
            &mut self,
            _lhs: &[compute::Vector],
            _rhs: &[compute::Vector],
            _cancel: &AtomicBool,
        ) -> Result<Vec<compute::Vector>, compute::AcceleratorFailure> {
            self.calls += 1;
            Ok(std::mem::take(&mut self.output))
        }
    }

    #[test]
    fn miri_cpu_reference_and_mock_accelerator_fallback() {
        let cancel = AtomicBool::new(false);
        let lhs = [[1.0, -2.0, 3.0], [0.0, -0.0, 2.0]];
        let rhs = [[4.0, 2.0, -1.0], [1.0, 0.0, 3.0]];
        let mut mock = MockAccelerator {
            output: vec![[99.0; 3]],
            calls: 0,
        };

        let result = compute::add_vectors(
            &lhs,
            &rhs,
            compute::ComputeMode::PreferAccelerator,
            Some(&mut mock),
            &cancel,
        )
        .expect("finite CPU reference");

        assert_eq!(result.values, vec![[5.0, 0.0, 2.0], [1.0, 0.0, 5.0]]);
        assert_eq!(
            result.backend,
            compute::Backend::CpuFallback(compute::AcceleratorFailure::InvalidOutput)
        );
        assert_eq!(mock.calls, 1);
    }

    #[test]
    fn miri_cpu_reference_chunk_boundaries_and_float_conversion() {
        let cancel = AtomicBool::new(false);
        for count in [0, 1, 63, 64, 255, 256, 257, 1025] {
            let lhs: Vec<_> = (0..count)
                .map(|i| [i as f32, if i % 2 == 0 { -0.0 } else { 0.25 }, f32::from_bits(1)])
                .collect();
            let rhs: Vec<_> = (0..count).map(|_| [1.0, 0.5, 1.0]).collect();
            let result = compute::add_vectors(
                &lhs,
                &rhs,
                compute::ComputeMode::CpuOnly,
                None,
                &cancel,
            )
            .expect("finite CPU reference");

            assert_eq!(result.values.len(), count);
            for i in 0..count {
                for axis in 0..3 {
                    let expected =
                        (f64::from(lhs[i][axis]) + f64::from(rhs[i][axis])) as f32;
                    assert_eq!(result.values[i][axis].to_bits(), expected.to_bits());
                }
            }
        }
    }

    struct DropProbe(Arc<AtomicUsize>);

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    // A safe Vec-backed lifetime model, not a production allocator.
    struct VecArena<T> {
        values: Vec<T>,
    }

    impl<T> VecArena<T> {
        fn with_capacity(capacity: usize) -> Self {
            Self { values: Vec::with_capacity(capacity) }
        }

        fn checkpoint(&self) -> usize {
            self.values.len()
        }

        fn push(&mut self, value: T) {
            self.values.push(value);
        }

        fn rewind(&mut self, checkpoint: usize) {
            assert!(checkpoint <= self.values.len());
            self.values.truncate(checkpoint);
        }
    }

    #[test]
    fn miri_vec_arena_rewind_drops_once_and_reuses_capacity() {
        let drops = Arc::new(AtomicUsize::new(0));
        let mut arena = VecArena::with_capacity(4);
        let capacity = arena.values.capacity();
        let outer = arena.checkpoint();

        arena.push(DropProbe(Arc::clone(&drops)));
        arena.push(DropProbe(Arc::clone(&drops)));
        let inner = arena.checkpoint();
        arena.push(DropProbe(Arc::clone(&drops)));

        arena.rewind(inner);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        arena.rewind(outer);
        assert_eq!(drops.load(Ordering::SeqCst), 3);
        assert_eq!(arena.values.capacity(), capacity);

        arena.push(DropProbe(Arc::clone(&drops)));
        drop(arena);
        assert_eq!(drops.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn miri_disjoint_borrows_remain_valid_across_mutation() {
        let mut values = [10_u32, 20, 30];
        let (head, tail) = values.split_at_mut(1);
        let first = &head[0];
        tail[0] = 21;
        assert_eq!(*first, 10);
        assert_eq!(values, [10, 21, 30]);
    }

    #[test]
    fn miri_maybe_uninit_prefix_and_primitive_codec_roundtrip() {
        let mut slots = [MaybeUninit::<u32>::uninit(); 4];
        for (index, slot) in slots.iter_mut().enumerate() {
            slot.write((index as u32) * 3);
        }

        // SAFETY: every slot was initialized above; MaybeUninit<u32> has the
        // same size and alignment as u32, and the slice covers exactly the array.
        let initialized =
            unsafe { std::slice::from_raw_parts(slots.as_ptr().cast::<u32>(), slots.len()) };
        assert_eq!(initialized, &[0, 3, 6, 9]);

        for bits in [0_u32, 0x8000_0000, 1, 0x7f7f_ffff] {
            let value = f32::from_bits(bits);
            assert_eq!(f32::from_le_bytes(value.to_le_bytes()).to_bits(), bits);
        }
    }
}
