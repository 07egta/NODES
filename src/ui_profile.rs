//! Opt-in UI update measurements. No per-update disk I/O or forced repaint.
use eframe::egui;
use serde_json::{Value, json};
use std::{cell::RefCell, fs::OpenOptions, path::Path, time::Instant};

const SAMPLE_LIMIT: usize = 8192;

thread_local! {
    static PROFILE: RefCell<Option<Profile>> = const { RefCell::new(None) };
}

#[derive(Default)]
struct Samples {
    total: u64,
    values: Vec<f64>,
}

impl Samples {
    fn record(&mut self, value: f64) {
        self.total = self.total.saturating_add(1);
        if self.values.len() < SAMPLE_LIMIT {
            self.values.push(value);
        }
    }

    fn summary(mut self) -> Value {
        self.values.sort_unstable_by(f64::total_cmp);
        let percentile = |percent: usize| {
            if self.values.is_empty() {
                None
            } else {
                Some(self.values[(self.values.len() * percent).div_ceil(100) - 1])
            }
        };
        json!({
            "total": self.total,
            "sampled": self.values.len(),
            "truncated": self.total > self.values.len() as u64,
            "p50_ms": percentile(50),
            "p95_ms": percentile(95),
            "p99_ms": percentile(99),
        })
    }
}

struct Profile {
    entry: Instant,
    first_update: Option<f64>,
    first_update_end: Option<f64>,
    previous_update: Option<Instant>,
    updates: Samples,
    event_updates: Samples,
    intervals: Samples,
}

fn milliseconds(seconds: std::time::Duration) -> f64 {
    seconds.as_secs_f64() * 1000.0
}

pub fn start(entry: Instant) {
    PROFILE.with(|slot| {
        *slot.borrow_mut() = Some(Profile {
            entry,
            first_update: None,
            first_update_end: None,
            previous_update: None,
            updates: Samples::default(),
            event_updates: Samples::default(),
            intervals: Samples::default(),
        });
    });
}

pub struct FrameSample {
    started: Instant,
    event_bearing: bool,
}

/// Times the app update callback, not tessellation, GPU submission or presentation.
pub fn begin(ctx: &egui::Context) -> Option<FrameSample> {
    PROFILE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let profile = slot.as_mut()?;
        let started = Instant::now();
        if profile.first_update.is_none() {
            profile.first_update = Some(milliseconds(started.duration_since(profile.entry)));
        }
        if let Some(previous) = profile.previous_update.replace(started) {
            profile
                .intervals
                .record(milliseconds(started.duration_since(previous)));
        }
        Some(FrameSample {
            started,
            event_bearing: ctx.input(|input| !input.events.is_empty()),
        })
    })
}

impl Drop for FrameSample {
    fn drop(&mut self) {
        let ended = Instant::now();
        PROFILE.with(|slot| {
            if let Some(profile) = slot.borrow_mut().as_mut() {
                if profile.first_update_end.is_none() {
                    profile.first_update_end =
                        Some(milliseconds(ended.duration_since(profile.entry)));
                }
                let elapsed = milliseconds(ended.duration_since(self.started));
                profile.updates.record(elapsed);
                if self.event_bearing {
                    profile.event_updates.record(elapsed);
                }
            }
        });
    }
}

/// Reject destinations that are already unusable before starting the UI.
pub fn validate_destination(path: &Path) -> Result<(), &'static str> {
    if path.extension().and_then(|ext| ext.to_str()) != Some("json") || path.exists() {
        return Err("UI profile needs a new .json output path");
    }
    // A single filename has an empty parent and resolves against the current directory.
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        && !parent.is_dir()
    {
        return Err("UI profile output folder must already exist");
    }
    Ok(())
}

pub fn finish(path: &Path) -> Result<(), String> {
    let profile = PROFILE.with(|slot| slot.borrow_mut().take());
    let Some(profile) = profile else {
        return Err("UI profile not initialized".into());
    };
    let report = json!({
        "schema": 1,
        "package_version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "architecture": std::env::consts::ARCH,
        "sample_limit_per_metric": SAMPLE_LIMIT,
        "sampling": "first samples only; no forced redraw",
        "first_update_since_main_entry_ms": profile.first_update,
        "first_update_end_since_main_entry_ms": profile.first_update_end,
        "app_update": profile.updates.summary(),
        "event_bearing_app_update": profile.event_updates.summary(),
        "update_start_interval_including_idle": profile.intervals.summary(),
        "limitations": "CPU wall-clock callback only; intervals include idle; not presented FPS, input-to-photon latency, or memory",
    });
    // Never replace an existing report or user file, even if another process created it.
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| error.to_string())?;
    serde_json::to_writer_pretty(file, &report).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_samples_have_null_percentiles() {
        let report = Samples::default().summary();
        assert_eq!(report["total"], 0);
        assert!(report["p95_ms"].is_null());
        assert_eq!(report["truncated"], false);
    }

    #[test]
    fn percentiles_use_nearest_rank_and_record_the_cap() {
        let mut samples = Samples::default();
        for index in (1..=SAMPLE_LIMIT).rev() {
            samples.record(index as f64);
        }
        samples.record(1_000_000.0);
        let report = samples.summary();
        assert_eq!(report["total"], SAMPLE_LIMIT + 1);
        assert_eq!(report["sampled"], SAMPLE_LIMIT);
        assert_eq!(report["truncated"], true);
        assert_eq!(report["p50_ms"], 4096.0);
        assert_eq!(report["p95_ms"], 7783.0);
        assert_eq!(report["p99_ms"], 8111.0);
    }

    #[test]
    fn rejects_a_missing_profile_parent_before_launch() {
        let executable = std::env::current_exe().unwrap();
        let existing = executable.parent().unwrap();
        let uncreated = existing.join(format!("missing-profile-parent-{}", std::process::id()));

        assert!(!uncreated.exists());
        assert!(validate_destination(&uncreated.join("計測.json")).is_err());
        assert!(validate_destination(&executable.join("計測.json")).is_err());
        assert!(
            validate_destination(&existing.join(format!("計測-{}.json", std::process::id())))
                .is_ok()
        );
        assert!(
            validate_destination(Path::new(&format!("計測-{}.json", std::process::id()))).is_ok()
        );
    }

    #[test]
    fn disabled_profile_does_not_sample() {
        let context = egui::Context::default();
        assert!(begin(&context).is_none());
    }
}
