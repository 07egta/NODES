//! Root-window placement only. The renderer and egui DPI/input paths remain
//! owned by eframe/winit; this adapter never changes process DPI awareness.

#[path = "window_placement_policy.rs"]
mod policy;

use crate::{app::NodesApp, ui_polish};
use eframe::egui;
use policy::{Monitor, Rect, fit, title_reachable};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    mem::size_of,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO},
    UI::{
        HiDpi::{
            DPI_AWARENESS_PER_MONITOR_AWARE, GetAwarenessFromDpiAwarenessContext, GetDpiForWindow,
            GetThreadDpiAwarenessContext,
        },
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
        WindowsAndMessaging::{
            GetWindowRect, IsIconic, IsZoomed, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER,
            SetWindowPos,
        },
    },
};

const POLL: Duration = Duration::from_secs(1);
const MAX_RECORD: u64 = 128;

fn native_rect(raw: RECT) -> Option<Rect> {
    Rect::new(raw.left, raw.top, raw.right, raw.bottom)
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> i32 {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        rcMonitor: RECT::default(),
        rcWork: RECT::default(),
        dwFlags: 0,
    };
    // SAFETY: the handle is supplied by EnumDisplayMonitors and info has the
    // required size. data points to our live Vec during the synchronous call.
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return 0;
    }
    let Some(work) = native_rect(info.rcWork) else {
        return 0;
    };
    let monitors = unsafe { &mut *(data as *mut Vec<Monitor>) };
    monitors.push(Monitor {
        work,
        primary: info.dwFlags & 1 != 0, // MONITORINFOF_PRIMARY
    });
    1
}

fn monitor_layout() -> Option<Vec<Monitor>> {
    let mut monitors = Vec::new();
    // SAFETY: no HDC/clip; callback and Vec remain live for the synchronous
    // enumeration. A failed/partial enumeration is not a usable topology.
    let ok = unsafe {
        EnumDisplayMonitors(
            null_mut(),
            null(),
            Some(collect_monitor),
            (&mut monitors as *mut Vec<Monitor>) as LPARAM,
        )
    };
    if ok == 0 || monitors.is_empty() {
        return None;
    }
    monitors.sort_unstable();
    monitors.dedup();
    Some(monitors)
}

fn current_rect(hwnd: HWND) -> Option<Rect> {
    let mut rect = RECT::default();
    // SAFETY: HWND comes from the live frame and rect is writable.
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0)
        .then(|| native_rect(rect))
        .flatten()
}

fn set_rect(hwnd: HWND, rect: Rect) -> bool {
    // SAFETY: HWND is the live root window. Width/height are positive i32;
    // no z-order change or activation, and no asynchronous pointer transfer.
    unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            rect.left,
            rect.top,
            rect.width(),
            rect.height(),
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
        ) != 0
    }
}

fn load(path: &Path) -> Option<Rect> {
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(MAX_RECORD + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MAX_RECORD {
        return None;
    }
    Rect::decode(&text)
}

fn store(path: &Path, rect: Rect) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Window placement has no parent"))?;
    fs::create_dir_all(parent)?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp = parent.join(format!(
        "window-placement-{}-{nonce}.tmp",
        std::process::id()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = file
        .write_all(rect.encode().as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    let result = result.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

struct Placement {
    path: Option<PathBuf>,
    saved: Option<Rect>,
    last: Option<Rect>,
    monitors: Vec<Monitor>,
    dpi: u32,
    next_poll: Option<Instant>,
    initialized: bool,
    recheck: bool,
}

impl Placement {
    fn new() -> Self {
        let path = ui_polish::settings_path().map(|p| p.with_file_name("window-placement.txt"));
        let saved = path.as_deref().and_then(load);
        Self {
            path,
            saved,
            last: None,
            monitors: Vec::new(),
            dpi: 0,
            next_poll: None,
            initialized: false,
            recheck: false,
        }
    }

    fn tick(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        ctx.request_repaint_after(POLL);
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = handle.hwnd.get() as HWND;
        // SAFETY: all calls use the live HWND or the current GUI thread.
        // Do not mix DPI-virtualized window coordinates with monitor pixels.
        if unsafe {
            GetAwarenessFromDpiAwarenessContext(GetThreadDpiAwarenessContext())
                != DPI_AWARENESS_PER_MONITOR_AWARE
                || IsIconic(hwnd) != 0
                || IsZoomed(hwnd) != 0
        } {
            return;
        }
        let Some(current) = current_rect(hwnd) else {
            return;
        };
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 {
            return;
        }
        let now = Instant::now();
        let closing = ctx.input(|input| input.viewport().close_requested());
        let poll = closing || self.next_poll.is_none_or(|next| now >= next);
        if !poll {
            if self.initialized && title_reachable(current, &self.monitors, dpi) {
                self.last = Some(current);
            }
            return;
        }
        self.next_poll = Some(now + POLL);
        let Some(monitors) = monitor_layout() else {
            return;
        };
        if closing {
            // Never move a window while a close/confirmation is pending.
            if title_reachable(current, &monitors, dpi) {
                self.last = Some(current);
            }
            return;
        }

        // Do not fight native title-bar dragging or an egui pointer gesture.
        if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) } < 0
            || ctx.input(|input| input.pointer.any_down())
        {
            return;
        }
        let first = !self.initialized;
        let changed = !first && (self.monitors != monitors || self.dpi != dpi);
        let target = if first {
            self.saved.and_then(|saved| fit(saved, &monitors))
        } else {
            None
        };
        let target = target.or_else(|| {
            (changed || self.recheck || !title_reachable(current, &monitors, dpi))
                .then(|| fit(current, &monitors))
                .flatten()
        });
        let moving = target.is_some_and(|target| target != current);
        if let Some(target) = target
            && target != current
            && !set_rect(hwnd, target)
        {
            // Keep the previous topology and retry on a later normal frame.
            return;
        }

        // Let winit process WM_DPICHANGED; one additional fit on the next poll
        // handles the resulting outer-size change without a resize loop when
        // the platform's minimum size exceeds a tiny monitor's work area.
        self.recheck = moving && (first || changed);
        self.initialized = true;
        self.monitors = monitors;
        self.dpi = dpi;
        if let Some(actual) = current_rect(hwnd)
            && title_reachable(actual, &self.monitors, dpi)
        {
            self.last = Some(actual);
        }
    }
}

impl Drop for Placement {
    fn drop(&mut self) {
        if !std::thread::panicking()
            && let (Some(path), Some(last)) = (&self.path, self.last)
            && self.saved != Some(last)
            && let Err(error) = store(path, last)
        {
            eprintln!("Window placement could not be saved: {error}");
        }
    }
}

/// Only the normal root desktop session is wrapped. Diagnostic probes,
/// screenshots and explicit compact-window sessions retain their old geometry.
pub(crate) struct PlacementApp {
    inner: NodesApp,
    placement: Placement,
}

impl PlacementApp {
    pub(crate) fn new(inner: NodesApp) -> Self {
        Self {
            inner,
            placement: Placement::new(),
        }
    }
}

impl eframe::App for PlacementApp {
    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        // Keep NodesApp's emergency recovery checkpoint when wrapped.
        self.inner.on_exit(gl);
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.placement.tick(ctx, frame);
        self.inner.update(ctx, frame);
    }
}
