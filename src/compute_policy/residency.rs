//! Kernel-neutral, worker-owned cache of resident allocation handles.
//!
//! Budgets are logical byte counts, not driver/physical VRAM measurements.
//! A caller must charge all external live and planned allocations, including
//! staging/readback. Acquire inputs before planning; prepare before allocating.
//! A pin is released only after the caller establishes GPU completion (or
//! device retirement), never merely because a graph edit or cancel occurred.
//! The caller must not retain independent clones of cached allocation handles.

use super::{self as policy, Mode, Precision, Profile, Resources, Route, Workload};
use std::collections::VecDeque;
use std::sync::Arc;

/// Conservative configurable starting point for shared-memory machines.
pub const DEFAULT_RESIDENT_BUDGET: u64 = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 256;

/// Monotonic worker epochs; use a fresh cache for a different worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Epoch {
    pub adapter_generation: u64,
    pub graph_revision: u64,
}

/// Revisions and format identifiers must describe immutable content. Never
/// use a pointer or a truncated hash alone as a content identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResidentKey {
    pub epoch: Epoch,
    pub producer: u64,
    pub producer_revision: u64,
    pub input_revision: u64,
    pub kernel_revision: u64,
    pub output_slot: u32,
    pub format: u32,
}

/// Extra bytes include ALL allocations not already owned by this cache,
/// including existing external buffers, planned allocations and scratch.
/// A binding limit is a device limit, not a memory budget. Count new
/// resident entries separately from transient allocations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Admission {
    pub additional_bytes: u64,
    pub new_entries: usize,
    pub largest_binding_bytes: u64,
    pub max_binding_bytes: u64,
}

/// The caller stamps an actual measured profile at the start of measurement.
/// A graph/device epoch change makes the sample ineligible for Auto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EpochProfile {
    pub epoch: Epoch,
    pub profile: Profile,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InsertError<E> {
    StaleEpoch,
    Duplicate,
    ResourceLimit,
    Create(E),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    Current,
    Discarded,
    Unknown,
}

/// Unforgeable identity, local to a single acquisition. No automatic
/// release on drop: dropping a token does not prove GPU completion.
pub struct UseToken(Arc<()>);

struct Entry<T> {
    key: ResidentKey,
    bytes: u64,
    value: T,
    pin: Option<Arc<()>>,
}

pub struct ResidentCache<T> {
    epoch: Epoch,
    budget: u64,
    entries: VecDeque<Entry<T>>,
}

impl<T> ResidentCache<T> {
    pub fn new(epoch: Epoch, budget: u64) -> Self {
        Self {
            epoch,
            budget,
            entries: VecDeque::new(),
        }
    }

    pub fn epoch(&self) -> Epoch {
        self.epoch
    }

    pub fn budget_bytes(&self) -> u64 {
        self.budget
    }

    /// Apply a smaller/larger logical budget, e.g. on shared-memory pressure.
    /// External bytes must still be charged. A reduction that would need to
    /// free an in-flight handle is rejected without changing the budget.
    pub fn set_budget(&mut self, budget: u64, external_bytes: u64) -> bool {
        if self
            .minimum_required(external_bytes, 0)
            .is_none_or(|required| required > budget)
        {
            return false;
        }
        self.budget = budget;
        self.make_room(external_bytes, 0)
    }

    pub fn resident_bytes(&self) -> u64 {
        self.entries.iter().map(|entry| entry.bytes).sum()
    }

    pub fn pinned_bytes(&self) -> u64 {
        self.entries
            .iter()
            .filter(|entry| entry.pin.is_some())
            .map(|entry| entry.bytes)
            .sum()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn minimum_required(&self, extra: u64, new_entries: usize) -> Option<u64> {
        let pinned = self.entries.iter().filter(|entry| entry.pin.is_some());
        let count = pinned.count().checked_add(new_entries)?;
        if count > MAX_ENTRIES {
            return None;
        }
        self.pinned_bytes().checked_add(extra)
    }

    /// Best-case footprint after idle LRU eviction. Inputs required for
    /// this operation must already be pinned. Overflow fails closed.
    pub fn resources(&self, available: bool, admission: Admission) -> Resources {
        Resources {
            available,
            required_bytes: self
                .minimum_required(admission.additional_bytes, admission.new_entries)
                .unwrap_or(0),
            budget_bytes: self.budget,
            largest_binding_bytes: admission.largest_binding_bytes,
            max_binding_bytes: admission.max_binding_bytes,
        }
    }

    /// Pure decision; never allocates or evicts, including on a CPU route.
    /// Existing policy requires exact kernel/size/transfers/cold-state
    /// matching, real wall-time samples, and preserves exact CAD on CPU.
    pub fn route(
        &self,
        mode: Mode,
        precision: Precision,
        workload: Workload,
        admission: Admission,
        available: bool,
        profile: Option<EpochProfile>,
    ) -> Route {
        let available = available && workload.adapter_generation == self.epoch.adapter_generation;
        policy::choose(
            mode,
            precision,
            workload,
            self.resources(available, admission),
            profile
                .filter(|sample| sample.epoch == self.epoch)
                .map(|sample| sample.profile),
        )
    }

    /// Select and admit a GPU operation in one exclusive worker call.
    /// CPU choices leave existing residency alone. A GPU choice means the
    /// caller may now allocate the charged resources, not that dispatch or
    /// result verification succeeded. Use the existing kernel CPU fallback
    /// when allocation, device, dispatch or verification fails.
    pub fn prepare_route(
        &mut self,
        mode: Mode,
        precision: Precision,
        workload: Workload,
        admission: Admission,
        available: bool,
        profile: Option<EpochProfile>,
    ) -> Route {
        let route = self.route(mode, precision, workload, admission, available, profile);
        if matches!(route, Route::GpuPreferred | Route::GpuMeasured) && !self.prepare(admission) {
            Route::CpuResourceLimit
        } else {
            route
        }
    }

    /// Evict oldest idle entries until planned extra bytes/entry count fit.
    /// A false result changes nothing. On success, perform the allocation
    /// on this worker before another admission; subsequent admissions must
    /// count any external allocation still alive.
    pub fn prepare(&mut self, admission: Admission) -> bool {
        let resources = self.resources(true, admission);
        if resources.required_bytes == 0
            || resources.required_bytes > resources.budget_bytes
            || resources.largest_binding_bytes > resources.max_binding_bytes
            || resources.largest_binding_bytes > resources.required_bytes
        {
            return false;
        }
        self.make_room(admission.additional_bytes, admission.new_entries)
    }

    fn make_room(&mut self, extra: u64, new_entries: usize) -> bool {
        if self
            .minimum_required(extra, new_entries)
            .is_none_or(|required| required > self.budget)
        {
            return false;
        }
        while self.resident_bytes() > self.budget - extra
            || self.entries.len() > MAX_ENTRIES - new_entries
        {
            let Some(index) = self.entries.iter().position(|entry| entry.pin.is_none()) else {
                return false;
            };
            drop(self.entries.remove(index));
        }
        true
    }

    /// Create an owned, ready-to-use allocation only after admission. The
    /// closure must not leave work in flight on error or success. Charge
    /// its peak external/staging allocations as `external_bytes`. Physical
    /// driver memory may outlive dropped handles; this is a logical budget.
    pub fn insert_with<E>(
        &mut self,
        key: ResidentKey,
        bytes: u64,
        external_bytes: u64,
        create: impl FnOnce() -> Result<T, E>,
    ) -> Result<(), InsertError<E>> {
        if key.epoch != self.epoch {
            return Err(InsertError::StaleEpoch);
        }
        if self.entries.iter().any(|entry| entry.key == key) {
            return Err(InsertError::Duplicate);
        }
        let Some(extra) = bytes.checked_add(external_bytes) else {
            return Err(InsertError::ResourceLimit);
        };
        if bytes == 0 || !self.make_room(extra, 1) {
            return Err(InsertError::ResourceLimit);
        }
        let value = create().map_err(InsertError::Create)?;
        self.entries.push_back(Entry {
            key,
            bytes,
            value,
            pin: None,
        });
        Ok(())
    }

    /// Exclusively pin a ready entry and promote it to most-recently-used.
    /// A second acquisition of the same entry waits/misses conservatively.
    pub fn acquire(&mut self, key: ResidentKey) -> Option<UseToken> {
        if key.epoch != self.epoch {
            return None;
        }
        let index = self
            .entries
            .iter()
            .position(|entry| entry.key == key && entry.pin.is_none())?;
        let mut entry = self.entries.remove(index)?;
        let token = Arc::new(());
        entry.pin = Some(Arc::clone(&token));
        self.entries.push_back(entry);
        Some(UseToken(token))
    }

    fn token_index(&self, token: &UseToken) -> Option<usize> {
        self.entries.iter().position(|entry| {
            entry
                .pin
                .as_ref()
                .is_some_and(|pin| Arc::ptr_eq(pin, &token.0))
        })
    }

    pub fn value(&self, token: &UseToken) -> Option<&T> {
        let entry = self.entries.get(self.token_index(token)?)?;
        (entry.key.epoch == self.epoch).then_some(&entry.value)
    }

    /// Call only after a fence/readback or confirmed device retirement.
    /// Cancellation requires `discard = true`, but is NOT a completion fence.
    /// Stale results must never be published even if the GPU succeeded.
    pub fn finish(&mut self, token: &UseToken, discard: bool) -> Completion {
        let Some(index) = self.token_index(token) else {
            return Completion::Unknown;
        };
        if discard || self.entries[index].key.epoch != self.epoch {
            drop(self.entries.remove(index));
            Completion::Discarded
        } else {
            self.entries[index].pin = None;
            Completion::Current
        }
    }

    /// A graph edit or device replacement invalidates all old entries.
    /// Pinned allocations remain charged until completion. Regressing
    /// epochs are rejected so a stale key cannot become current again.
    pub fn advance_epoch(&mut self, next: Epoch) -> bool {
        if next.adapter_generation < self.epoch.adapter_generation
            || next.graph_revision < self.epoch.graph_revision
        {
            return false;
        }
        if next != self.epoch {
            self.epoch = next;
            self.release_idle();
        }
        true
    }

    /// After confirmed retirement of an older device and quiescence of its
    /// commands, reclaim its handles even if an acquisition token was lost.
    /// Merely observing device loss or requesting cancellation is not proof.
    /// Current and future generations are never accepted by this operation.
    pub fn release_retired_generation(&mut self, generation: u64) -> bool {
        if generation >= self.epoch.adapter_generation {
            return false;
        }
        self.entries
            .retain(|entry| entry.key.epoch.adapter_generation != generation);
        true
    }

    /// Memory-pressure/idle hook. The worker must keep the cache alive until
    /// its outstanding pins are finished (including during shutdown).
    pub fn release_idle(&mut self) {
        self.entries.retain(|entry| entry.pin.is_some());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute::{
        AcceleratorFailure, Backend, ComputeMode, Vector, VectorAccelerator, add_vectors,
    };
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::atomic::AtomicBool;
    use std::time::Duration;

    const EPOCH: Epoch = Epoch {
        adapter_generation: 1,
        graph_revision: 1,
    };

    fn key(producer: u64) -> ResidentKey {
        ResidentKey {
            epoch: EPOCH,
            producer,
            producer_revision: 1,
            input_revision: 1,
            kernel_revision: 1,
            output_slot: 0,
            format: 1,
        }
    }

    fn insert(cache: &mut ResidentCache<u64>, id: u64, bytes: u64) {
        cache
            .insert_with(key(id), bytes, 0, || Ok::<_, ()>(id))
            .unwrap();
    }

    fn admission(bytes: u64, entries: usize) -> Admission {
        Admission {
            additional_bytes: bytes,
            new_entries: entries,
            largest_binding_bytes: bytes,
            max_binding_bytes: 100,
        }
    }

    #[test]
    fn lru_evicts_only_idle_entries() {
        let mut cache = ResidentCache::new(EPOCH, 100);
        insert(&mut cache, 1, 30);
        insert(&mut cache, 2, 30);
        insert(&mut cache, 3, 30);
        let first = cache.acquire(key(1)).unwrap();
        assert_eq!(cache.finish(&first, false), Completion::Current);
        let third = cache.acquire(key(3)).unwrap();
        assert!(cache.acquire(key(3)).is_none());
        insert(&mut cache, 4, 40);
        assert_eq!(cache.resident_bytes(), 100);
        assert!(cache.acquire(key(2)).is_none());
        assert_eq!(cache.value(&third), Some(&3));
        assert_eq!(cache.finish(&third, false), Completion::Current);
        assert!(cache.acquire(key(1)).is_some());
    }

    #[test]
    fn old_graph_and_device_pins_stay_charged_until_completion() {
        let mut cache = ResidentCache::new(EPOCH, 100);
        insert(&mut cache, 1, 60);
        insert(&mut cache, 2, 40);
        let token = cache.acquire(key(1)).unwrap();
        let next = Epoch {
            adapter_generation: 2,
            graph_revision: 2,
        };
        assert!(cache.advance_epoch(next));
        assert_eq!(cache.resident_bytes(), 60);
        assert_eq!(cache.pinned_bytes(), 60);
        assert!(cache.value(&token).is_none());
        assert!(cache.acquire(key(1)).is_none());
        assert!(!cache.advance_epoch(EPOCH));
        assert_eq!(
            cache.insert_with(key(2), 1, 0, || Ok::<_, ()>(2)),
            Err(InsertError::StaleEpoch)
        );
        let new_key = ResidentKey {
            epoch: next,
            ..key(1)
        };
        assert_eq!(
            cache.insert_with(new_key, 50, 0, || Ok::<_, ()>(1)),
            Err(InsertError::ResourceLimit)
        );
        assert_eq!(cache.finish(&token, false), Completion::Discarded);
        assert!(cache.is_empty());
        cache
            .insert_with(new_key, 50, 0, || Ok::<_, ()>(1))
            .unwrap();
        assert_eq!(cache.finish(&token, false), Completion::Unknown);
    }

    #[test]
    fn content_keys_and_cross_cache_tokens_are_distinct() {
        let mut a = ResidentCache::new(EPOCH, 100);
        let mut b = ResidentCache::new(EPOCH, 100);
        insert(&mut a, 1, 10);
        insert(&mut b, 1, 10);
        let token = a.acquire(key(1)).unwrap();
        assert!(b.value(&token).is_none());
        assert_eq!(b.finish(&token, true), Completion::Unknown);
        for distinct in [
            ResidentKey {
                input_revision: 2,
                ..key(1)
            },
            ResidentKey {
                producer_revision: 2,
                ..key(1)
            },
            ResidentKey {
                kernel_revision: 2,
                ..key(1)
            },
            ResidentKey {
                output_slot: 1,
                ..key(1)
            },
            ResidentKey {
                format: 2,
                ..key(1)
            },
        ] {
            assert!(a.acquire(distinct).is_none());
        }
        assert_eq!(a.finish(&token, true), Completion::Discarded);
        assert!(a.is_empty());
        assert_eq!(b.len(), 1);
    }

    #[test]
    fn failed_admission_does_not_allocate_or_evict() {
        let mut cache = ResidentCache::new(EPOCH, 100);
        insert(&mut cache, 1, 60);
        insert(&mut cache, 2, 20);
        let token = cache.acquire(key(1)).unwrap();
        let calls = Cell::new(0);
        for (bytes, external) in [(41, 0), (1, 40), (u64::MAX, 1), (0, 0)] {
            assert_eq!(
                cache.insert_with(key(3), bytes, external, || {
                    calls.set(calls.get() + 1);
                    Ok::<_, ()>(3)
                }),
                Err(InsertError::ResourceLimit)
            );
        }
        assert_eq!(calls.get(), 0);
        assert_eq!(cache.resident_bytes(), 80);
        assert_eq!(
            cache.insert_with(key(2), 1, 0, || Ok::<_, ()>(2)),
            Err(InsertError::Duplicate)
        );
        assert!(!cache.prepare(admission(41, 1)));
        assert_eq!(cache.resident_bytes(), 80);
        assert_eq!(cache.finish(&token, false), Completion::Current);
    }

    #[test]
    fn allocation_error_leaves_no_phantom_entry_and_eviction_drops_handles() {
        struct Allocation(Rc<Cell<usize>>);
        impl Drop for Allocation {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }
        let drops = Rc::new(Cell::new(0));
        let mut cache = ResidentCache::new(EPOCH, 10);
        cache
            .insert_with(key(1), 10, 0, || Ok::<_, ()>(Allocation(Rc::clone(&drops))))
            .unwrap();
        let token = cache.acquire(key(1)).unwrap();
        cache.release_idle();
        assert_eq!(drops.get(), 0);
        assert_eq!(cache.finish(&token, false), Completion::Current);
        let result = cache.insert_with(key(2), 10, 0, || {
            assert_eq!(drops.get(), 1);
            Err("allocation failed")
        });
        assert_eq!(result, Err(InsertError::Create("allocation failed")));
        assert!(cache.is_empty());
        assert_eq!(cache.resident_bytes(), 0);
    }

    #[test]
    fn entry_count_is_bounded_even_with_tiny_allocations() {
        let mut cache = ResidentCache::new(EPOCH, 1000);
        for id in 0..MAX_ENTRIES as u64 {
            insert(&mut cache, id, 1);
        }
        insert(&mut cache, MAX_ENTRIES as u64, 1);
        assert_eq!(cache.len(), MAX_ENTRIES);
        assert!(cache.acquire(key(0)).is_none());
        assert!(!cache.prepare(admission(1, usize::MAX)));
        assert_eq!(cache.len(), MAX_ENTRIES);
    }

    const WORK: Workload = Workload {
        kernel_revision: 1,
        adapter_generation: 1,
        elements: 1024,
        upload_bytes: 32,
        download_bytes: 16,
        cold: false,
    };

    fn profile(workload: Workload, cpu: u64, gpu: u64) -> EpochProfile {
        EpochProfile {
            epoch: EPOCH,
            profile: Profile {
                workload,
                samples: 5,
                cpu_wall: Duration::from_micros(cpu),
                gpu_wall: Duration::from_micros(gpu),
            },
        }
    }

    #[test]
    fn measured_routing_accounts_for_pins_transfer_and_binding_limits() {
        let mut cache = ResidentCache::new(EPOCH, 100);
        insert(&mut cache, 1, 60);
        insert(&mut cache, 2, 40);
        let pin = cache.acquire(key(1)).unwrap();
        let route = |work, request, measured| {
            cache.route(
                Mode::Auto,
                Precision::ApproximateValidated,
                work,
                request,
                true,
                measured,
            )
        };
        let p = Some(profile(WORK, 100, 80));
        assert_eq!(route(WORK, admission(40, 1), p), Route::GpuMeasured);
        assert_eq!(route(WORK, admission(41, 1), p), Route::CpuResourceLimit);
        assert_eq!(route(WORK, admission(40, 1), None), Route::CpuUnmeasured);
        assert_eq!(
            route(WORK, admission(40, 1), Some(profile(WORK, 100, 81))),
            Route::CpuNotFaster
        );
        let changed_transfer = Workload {
            upload_bytes: 0,
            ..WORK
        };
        assert_eq!(
            route(changed_transfer, admission(40, 1), p),
            Route::CpuUnmeasured
        );
        let changed_kernel = Workload {
            kernel_revision: 2,
            ..WORK
        };
        assert_eq!(
            route(changed_kernel, admission(40, 1), p),
            Route::CpuUnmeasured
        );
        let binding_limit = Admission {
            max_binding_bytes: 39,
            ..admission(40, 1)
        };
        assert_eq!(route(WORK, binding_limit, p), Route::CpuResourceLimit);
        assert_eq!(
            route(
                Workload {
                    adapter_generation: 2,
                    ..WORK
                },
                admission(40, 1),
                p
            ),
            Route::CpuUnavailable
        );
        assert_eq!(cache.resident_bytes(), 100);
        assert_eq!(
            cache.prepare_route(
                Mode::Auto,
                Precision::ApproximateValidated,
                WORK,
                admission(40, 1),
                true,
                None
            ),
            Route::CpuUnmeasured
        );
        assert_eq!(cache.resident_bytes(), 100);
        assert_eq!(
            cache.prepare_route(
                Mode::Auto,
                Precision::ApproximateValidated,
                WORK,
                admission(40, 1),
                true,
                p
            ),
            Route::GpuMeasured
        );
        assert_eq!(cache.resident_bytes(), 60);
        assert_eq!(cache.finish(&pin, false), Completion::Current);
    }

    #[test]
    fn stale_profiles_cannot_dispatch_after_graph_edit() {
        let mut cache = ResidentCache::<u64>::new(EPOCH, 100);
        let next = Epoch {
            graph_revision: 2,
            ..EPOCH
        };
        let measured = profile(WORK, 100, 50);
        assert!(cache.advance_epoch(next));
        let route = |sample| {
            cache.route(
                Mode::Auto,
                Precision::ApproximateValidated,
                WORK,
                admission(40, 1),
                true,
                Some(sample),
            )
        };
        assert_eq!(route(measured), Route::CpuUnmeasured);
        assert_eq!(
            route(EpochProfile {
                epoch: next,
                ..measured
            }),
            Route::GpuMeasured
        );
    }

    #[test]
    fn budget_reduction_and_retired_device_respect_pins() {
        let mut cache = ResidentCache::new(EPOCH, 100);
        insert(&mut cache, 1, 60);
        insert(&mut cache, 2, 40);
        let token = cache.acquire(key(1)).unwrap();
        assert!(!cache.set_budget(69, 10));
        assert_eq!(cache.budget_bytes(), 100);
        assert_eq!(cache.resident_bytes(), 100);
        assert!(cache.set_budget(70, 10));
        assert_eq!(cache.budget_bytes(), 70);
        assert_eq!(cache.resident_bytes(), 60);
        assert!(!cache.release_retired_generation(EPOCH.adapter_generation));
        assert!(cache.advance_epoch(Epoch {
            adapter_generation: 2,
            ..EPOCH
        }));
        assert_eq!(cache.pinned_bytes(), 60);
        assert!(cache.release_retired_generation(EPOCH.adapter_generation));
        assert!(cache.is_empty());
        assert_eq!(cache.finish(&token, false), Completion::Unknown);
        assert!(cache.set_budget(0, 0));
    }

    #[test]
    fn route_cannot_bypass_precision_or_unavailable_adapter_and_falls_back() {
        struct Lost(usize);
        impl VectorAccelerator for Lost {
            fn add(
                &mut self,
                _: &[Vector],
                _: &[Vector],
                _: &AtomicBool,
            ) -> Result<Vec<Vector>, AcceleratorFailure> {
                self.0 += 1;
                Err(AcceleratorFailure::DeviceLost)
            }
        }
        let mut cache = ResidentCache::<u64>::new(EPOCH, 100);
        let request = Admission {
            largest_binding_bytes: 16,
            ..admission(64, 1)
        };
        let work = Workload {
            elements: 1,
            ..WORK
        };
        assert_eq!(
            cache.route(
                Mode::PreferGpu,
                Precision::ExactCad,
                WORK,
                request,
                true,
                None
            ),
            Route::CpuPrecision
        );
        assert_eq!(
            cache.route(
                Mode::PreferGpu,
                Precision::ApproximateValidated,
                WORK,
                request,
                false,
                None
            ),
            Route::CpuUnavailable
        );
        let mut adapter = Lost(0);
        let stop = AtomicBool::new(false);
        for (available, expected_calls, expected_backend) in [
            (false, 0, Backend::CpuForced),
            (
                true,
                1,
                Backend::CpuFallback(AcceleratorFailure::DeviceLost),
            ),
        ] {
            let route = cache.prepare_route(
                Mode::Auto,
                Precision::ApproximateValidated,
                work,
                request,
                available,
                Some(profile(work, 100, 50)),
            );
            let mode = if route == Route::GpuMeasured {
                ComputeMode::PreferAccelerator
            } else {
                ComputeMode::CpuOnly
            };
            let output = add_vectors(
                &[[1.0, 2.0, 3.0]],
                &[[4.0, 5.0, 6.0]],
                mode,
                Some(&mut adapter),
                &stop,
            )
            .unwrap();
            assert_eq!(output.values, vec![[5.0, 7.0, 9.0]]);
            assert_eq!(output.backend, expected_backend);
            assert_eq!(adapter.0, expected_calls);
        }
    }
}
