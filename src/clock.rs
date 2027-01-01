//! Monotonic clock used for the engine's own timing information.
//!
//! Every native target uses `std::time::Instant` unchanged. A bare
//! `wasm32-unknown-unknown` module (the SolidCraft plugin in
//! `plugins/solidcraft`) has no clock: there `std::time::Instant::now()`
//! panics, so this stand-in reports that no time passes. Timings then read
//! zero and time limits never expire by themselves; the plugin host bounds the
//! run with its own fuel and deadline instead.

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) use std::time::Instant;

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) use stopped::Instant;

#[cfg(any(test, all(target_arch = "wasm32", target_os = "unknown")))]
mod stopped {
    use std::time::Duration;

    /// Offset from a fixed origin; only explicit additions move it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    pub(crate) struct Instant(Duration);

    impl Instant {
        pub(crate) fn now() -> Self {
            Self(Duration::ZERO)
        }

        pub(crate) fn elapsed(&self) -> Duration {
            Duration::ZERO
        }
    }

    impl std::ops::Add<Duration> for Instant {
        type Output = Self;

        fn add(self, delay: Duration) -> Self {
            Self(self.0.saturating_add(delay))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::stopped::Instant;
    use std::time::Duration;

    #[test]
    fn stopped_clock_never_reaches_a_deadline() {
        let deadline = Instant::now() + Duration::from_millis(1);
        assert!(Instant::now() < deadline);
        assert_eq!(Instant::now().elapsed(), Duration::ZERO);
        assert_eq!(Instant::now() + Duration::MAX + Duration::MAX, {
            Instant::now() + Duration::MAX
        });
    }
}
