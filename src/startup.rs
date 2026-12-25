//! GUI startup diagnostics and explicit, non-destructive settings recovery.
//! A failed OpenGL context is never retried in the same winit event loop.

use crate::{app::NodesApp, ui_polish};
#[cfg(target_os = "windows")]
#[path = "window_placement.rs"]
mod window_placement;
use eframe::egui;
use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus},
    rc::Rc,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(30);
const FRAME_MARKER: &str = "frame-rendered";

#[derive(Default)]
pub(crate) struct GuiArgs {
    pub software: bool,
    pub compact: bool,
    pub open_file: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
}

impl GuiArgs {
    pub fn parse(args: &[OsString]) -> Result<Self, String> {
        let mut result = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--software-rendering") => result.software = true,
                Some("--compact-window") => result.compact = true,
                Some("--screenshot") => {
                    let path = args
                        .next()
                        .filter(|path| {
                            !path.is_empty() && !path.as_encoded_bytes().starts_with(b"--")
                        })
                        .ok_or("--screenshot requires an output path")?;
                    result.screenshot = Some(PathBuf::from(path));
                }
                _ if Path::new(arg)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("morph")) =>
                {
                    if result.open_file.replace(PathBuf::from(arg)).is_some() {
                        return Err("Only one .morph project may be opened at launch".into());
                    }
                }
                _ => return Err(format!("Unknown GUI argument: {}", arg.to_string_lossy())),
            }
        }
        Ok(result)
    }
}

/// Unique names avoid replacing an earlier recovery or a concurrent backup.
fn unique_suffix() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    format!("{}-{time}-{sequence}", std::process::id())
}

/// Explicit reset only. Close all NODES instances before running this command.
/// Moving a regular file into a newly created sibling directory preserves its
/// exact bytes, even if the settings are not UTF-8. No projects are touched.
fn reset_settings_at(path: &Path) -> io::Result<Option<PathBuf>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Ok(_) => return Err(io::Error::other("Settings path is not a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Settings path has no parent"))?;
    let suffix = unique_suffix();
    for index in 0..32 {
        let dir = parent.join(format!("settings-backup-{suffix}-{index}"));
        match fs::create_dir(&dir) {
            Ok(()) => {
                let backup = dir.join("settings.txt");
                if let Err(error) = fs::rename(path, &backup) {
                    let _ = fs::remove_dir(&dir);
                    return Err(error);
                }
                return Ok(Some(backup));
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("No unused settings backup directory"))
}

pub(crate) fn reset_settings() -> io::Result<Option<PathBuf>> {
    let path = ui_polish::settings_path()
        .ok_or_else(|| io::Error::other("Cannot locate the user settings directory"))?;
    reset_settings_at(&path)
}

/// Windows GUI executables often have no attached stderr. Keep diagnostics
/// outside the application directory, falling back to a new temporary log
/// when the normal user directory cannot be written.
fn write_diagnostic(name: &str, message: &str) -> Option<PathBuf> {
    let contents = format!(
        "NODES {} / {} {}\n{message}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    if let Some(path) = ui_polish::settings_path().map(|p| p.with_file_name(name))
        && let Some(parent) = path.parent()
        && fs::create_dir_all(parent).is_ok()
        && fs::write(&path, &contents).is_ok()
    {
        return Some(path);
    }
    #[cfg(target_os = "windows")]
    {
        let path = std::env::temp_dir().join(format!("NODES-{}-{name}", unique_suffix()));
        if let Ok(mut file) = OpenOptions::new().write(true).create_new(true).open(&path)
            && file.write_all(contents.as_bytes()).is_ok()
        {
            return Some(path);
        }
    }
    None
}

fn record_error(message: &str) -> Option<PathBuf> {
    eprintln!("{message}");
    write_diagnostic("startup-error.log", message)
}

fn install_panic_hook() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let previous = std::panic::take_hook();
    let recorded = AtomicBool::new(false);
    std::panic::set_hook(Box::new(move |info| {
        // Some worker panics can be caught; the log is evidence of a panic,
        // not a claim that the whole process crashed. Do not show a modal
        // dialog on arbitrary worker threads.
        if !recorded.swap(true, Ordering::Relaxed) {
            let _ = write_diagnostic("panic.log", &format!("Panic observed: {info}"));
        }
        previous(info);
    }));
}

#[cfg(target_os = "windows")]
fn notify_launch_failure(log: Option<&Path>, software: bool) {
    #[link(name = "user32")]
    unsafe extern "system" {
        #[link_name = "MessageBoxW"]
        fn message_box_w(
            window: *mut std::ffi::c_void,
            text: *const u16,
            caption: *const u16,
            kind: u32,
        ) -> i32;
    }
    let detail = log.map_or_else(
        || "ログを保存できませんでした。".to_owned(),
        |path| format!("詳細ログ: {}", path.display()),
    );
    let guidance = if software {
        "ソフトウェア描画でも起動できません。グラフィックスドライバーを確認してください。"
    } else {
        "NODES3D.exe --software-rendering で別プロセスとして再試行できます。"
    };
    let message = format!("NODES3D を起動または実行できませんでした。\n{guidance}\n{detail}");
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    let caption: Vec<u16> = "NODES3D - 起動エラー"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: Both buffers are live, NUL-terminated UTF-16 for the duration
    // of the synchronous Win32 call. A null HWND selects no owner window.
    unsafe {
        message_box_w(
            std::ptr::null_mut(),
            message.as_ptr(),
            caption.as_ptr(),
            0x10, // MB_OK | MB_ICONERROR
        );
    }
}

#[cfg(not(target_os = "windows"))]
fn notify_launch_failure(_log: Option<&Path>, _software: bool) {}

pub(crate) fn fail(message: &str) -> ! {
    let _ = record_error(message);
    std::process::exit(1);
}

struct ProbeReport {
    file: RefCell<File>,
    rendered: Cell<bool>,
}

impl ProbeReport {
    fn new(path: &Path, software: bool) -> io::Result<Self> {
        let report = Self {
            file: RefCell::new(OpenOptions::new().write(true).create_new(true).open(path)?),
            rendered: Cell::new(false),
        };
        report.record(if software {
            "starting: glow / software requested"
        } else {
            "starting: glow / hardware preferred"
        })?;
        Ok(report)
    }

    fn record(&self, message: &str) -> io::Result<()> {
        let mut file = self.file.borrow_mut();
        writeln!(file, "{message}")?;
        file.flush()
    }
}

/// The probe runs the real application, not a substitute empty window.
struct ProbeApp {
    inner: NodesApp,
    report: Rc<ProbeReport>,
    requested: bool,
}

impl eframe::App for ProbeApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.inner.update(ctx, frame);
        if self.requested {
            let captured = ctx.input(|input| {
                input.events.iter().find_map(|event| match event {
                    egui::Event::Screenshot { image, .. } => Some(
                        image.width() > 0
                            && image.height() > 0
                            && image.pixels.first().is_some_and(|first| {
                                image.pixels.iter().any(|pixel| pixel != first)
                            }),
                    ),
                    _ => None,
                })
            });
            if let Some(valid) = captured {
                if valid {
                    self.report
                        .rendered
                        .set(self.report.record(FRAME_MARKER).is_ok());
                } else {
                    let _ = self.report.record("error: empty or uniform screenshot");
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        } else {
            self.requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

pub(crate) fn launch(
    args: GuiArgs,
    probe_path: Option<PathBuf>,
    icon: egui::IconData,
) -> eframe::Result<()> {
    install_panic_hook();
    let report = probe_path.map(|path| {
        Rc::new(
            ProbeReport::new(&path, args.software)
                .unwrap_or_else(|error| fail(&format!("Cannot create startup report: {error}"))),
        )
    });
    let creator_report = report.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("NODES3D · Geometry Studio")
            .with_inner_size(if args.compact {
                [900., 600.]
            } else {
                [1200., 720.]
            })
            .with_min_inner_size([800., 540.])
            .with_icon(icon),
        renderer: eframe::Renderer::Glow,
        hardware_acceleration: if args.software {
            eframe::HardwareAcceleration::Off
        } else {
            eframe::HardwareAcceleration::Preferred
        },
        multisampling: 0,
        vsync: true,
        ..Default::default()
    };
    let software = args.software;
    let result = eframe::run_native(
        "NODES",
        options,
        Box::new(move |cc| {
            #[cfg(target_os = "windows")]
            let manage_window = !args.compact && args.screenshot.is_none();
            let inner = NodesApp::new(cc, args.open_file, args.screenshot);
            let app: Box<dyn eframe::App> = if let Some(report) = creator_report {
                let _ = report.record("app-created");
                Box::new(ProbeApp {
                    inner,
                    report,
                    requested: false,
                })
            } else {
                #[cfg(target_os = "windows")]
                if manage_window {
                    return Ok(Box::new(window_placement::PlacementApp::new(inner)));
                }
                Box::new(inner)
            };
            Ok(app)
        }),
    );
    if let Err(error) = &result {
        let message =
            format!("Glow startup/runtime error (software requested={software}): {error}");
        if let Some(report) = &report {
            let _ = report.record(&message);
        }
        let log = record_error(&message);
        // Diagnostic subprocesses must never wait on a modal dialog.
        if report.is_none() {
            notify_launch_failure(log.as_deref(), software);
        }
    }
    if let Some(report) = report
        && !report.rendered.get()
        && result.is_ok()
    {
        let _ = report.record("error: exited before a rendered frame");
        fail("Startup probe exited without a rendered frame.");
    }
    result
}

fn has_rendered_frame(report: &str) -> bool {
    report.lines().any(|line| line == FRAME_MARKER)
}

fn wait_bounded(child: &mut Child, timeout: Duration) -> io::Result<Option<ExitStatus>> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(Some(status)),
            Ok(None) => {}
            Err(error) => {
                if child.kill().is_ok() {
                    let _ = child.wait();
                }
                return Err(error);
            }
        }
        if start.elapsed() >= timeout {
            // Only the isolated diagnostic process is ever terminated.
            if let Err(error) = child.kill() {
                if child.try_wait()?.is_none() {
                    return Err(error);
                }
            } else {
                child.wait()?;
            }
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn attempt(executable: &Path, dir: &Path, software: bool) -> io::Result<(bool, String)> {
    let mode = if software { "software" } else { "preferred" };
    let report = dir.join(format!("{mode}.log"));
    let profile = dir.join(format!("{mode}-profile"));
    fs::create_dir(&profile)?;
    let mut command = Command::new(executable);
    command
        .arg("--startup-probe")
        .arg(&report)
        .env("LOCALAPPDATA", &profile)
        .env("XDG_DATA_HOME", &profile);
    if software {
        command.arg("--software-rendering");
    }
    let mut child = command.spawn()?;
    let Some(status) = wait_bounded(&mut child, ATTEMPT_TIMEOUT)? else {
        return Ok((false, "timed out (30 seconds)".into()));
    };
    let passed =
        status.success() && fs::read_to_string(&report).is_ok_and(|text| has_rendered_frame(&text));
    Ok((
        passed,
        format!("{status}; rendered frame verified={passed}"),
    ))
}

/// A new report directory prevents stale-success reuse and preserves evidence.
/// A software attempt is made in a fresh process only after preferred fails.
/// This checks startup; it does not kill or reopen a normal editing session.
pub(crate) fn check(dir: &Path) -> io::Result<bool> {
    fs::create_dir(dir)?;
    let dir = dir.canonicalize()?;
    let executable = std::env::current_exe()?;
    let mut summary = File::create(dir.join("summary.txt"))?;
    writeln!(
        summary,
        "NODES startup check; each attempt limited to 30 seconds"
    )?;
    summary.flush()?;
    for software in [false, true] {
        let mode = if software { "software" } else { "preferred" };
        let (passed, detail) = attempt(&executable, &dir, software)
            .unwrap_or_else(|error| (false, format!("could not complete probe: {error}")));
        writeln!(summary, "{mode}: {detail}")?;
        summary.flush()?;
        if passed {
            writeln!(summary, "recommended mode: {mode}")?;
            return Ok(true);
        }
    }
    writeln!(summary, "no mode passed; headless nodes-cli may still work")?;
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_unicode_and_uppercase_project_extension() {
        let options = GuiArgs::parse(&args(&[
            "--software-rendering",
            "--compact-window",
            "日本語の作品.MORPH",
        ]))
        .unwrap();
        assert!(options.software && options.compact);
        assert_eq!(
            options.open_file.as_deref(),
            Some(Path::new("日本語の作品.MORPH"))
        );
    }

    #[test]
    fn explorer_launch_argument_fixtures() {
        // Each element is an OS argument, not a shell-joined or whitespace-split command.
        for path in [
            r"C:\Users\Taro\Documents\日本語 作品.morph",
            r"C:\Users\Taro\Documents\space in name.MORPH",
            r"\\server\共有 フォルダー\作品.morph",
            "存在しない 作品.morph",
        ] {
            let parsed = GuiArgs::parse(&args(&[path])).unwrap();
            assert_eq!(parsed.open_file.as_deref(), Some(Path::new(path)));
        }
        let parsed = GuiArgs::parse(&args(&[
            "--compact-window",
            r"C:\作品 フォルダー\サンプル.morph",
            "--software-rendering",
        ]))
        .unwrap();
        assert!(parsed.compact && parsed.software);
        assert_eq!(
            parsed.open_file.as_deref(),
            Some(Path::new(r"C:\作品 フォルダー\サンプル.morph"))
        );
        assert!(GuiArgs::parse(&args(&["first.morph", "second.morph"])).is_err());
        assert!(GuiArgs::parse(&args(&["first.morph", "unsupported.step"])).is_err());
        assert!(GuiArgs::parse(&args(&["--unknown-option", "first.morph"])).is_err());
        assert!(GuiArgs::parse(&args(&[""])).is_err());
    }

    #[test]
    fn screenshot_argument_is_not_a_project() {
        let options = GuiArgs::parse(&args(&["--screenshot", "output.morph"])).unwrap();
        assert!(options.open_file.is_none());
        assert_eq!(
            options.screenshot.as_deref(),
            Some(Path::new("output.morph"))
        );
        assert!(GuiArgs::parse(&args(&["--screenshot"])).is_err());
        assert!(GuiArgs::parse(&args(&["--unknown"])).is_err());
    }

    #[test]
    fn screenshot_does_not_consume_a_following_option_as_its_path() {
        for invalid in [
            ["--screenshot", "--software-rendering"],
            ["--screenshot", "--compact-window"],
            ["--screenshot", ""],
        ] {
            assert!(GuiArgs::parse(&args(&invalid)).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn screenshot_path_keeps_software_and_compact_options() {
        for path in ["保存 画像.png", "./--proof.png"] {
            let options = GuiArgs::parse(&args(&[
                "--screenshot",
                path,
                "--software-rendering",
                "--compact-window",
            ]))
            .unwrap();
            assert_eq!(options.screenshot.as_deref(), Some(Path::new(path)));
            assert!(options.software && options.compact);
        }
    }

    struct SettingsFixture(PathBuf);

    impl SettingsFixture {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("NODES-設定-{}", unique_suffix()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for SettingsFixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn reset_preserves_corrupt_bytes_and_unrelated_files() {
        let fixture = SettingsFixture::new();
        let settings = fixture.0.join("settings.txt");
        let recovery = fixture.0.join("recovery.morph");
        let favorites = fixture.0.join("favorites.json");
        let corrupt = [0xff, 0xfe, 0x80, 0x00];
        fs::write(&settings, corrupt).unwrap();
        fs::write(&recovery, b"project").unwrap();
        fs::write(&favorites, b"favorites").unwrap();
        let backup = reset_settings_at(&settings).unwrap().unwrap();
        assert_eq!(fs::read(&backup).unwrap(), corrupt);
        assert!(!settings.exists());
        assert_eq!(fs::read(&recovery).unwrap(), b"project");
        assert_eq!(fs::read(&favorites).unwrap(), b"favorites");
        assert!(reset_settings_at(&settings).unwrap().is_none());

        fs::write(&settings, b"theme=dark").unwrap();
        let next = reset_settings_at(&settings).unwrap().unwrap();
        assert_ne!(backup, next);
        assert_eq!(fs::read(backup).unwrap(), corrupt);
        assert_eq!(fs::read(next).unwrap(), b"theme=dark");
    }

    #[test]
    fn reset_refuses_non_regular_settings_path() {
        let fixture = SettingsFixture::new();
        let settings = fixture.0.join("settings.txt");
        fs::create_dir(&settings).unwrap();
        let sentinel = settings.join("keep");
        fs::write(&sentinel, b"untouched").unwrap();
        assert!(reset_settings_at(&settings).is_err());
        assert_eq!(fs::read(sentinel).unwrap(), b"untouched");
    }

    #[test]
    fn startup_evidence_requires_exact_marker() {
        assert!(!has_rendered_frame("starting\napp-created\n"));
        assert!(!has_rendered_frame("error: frame-rendered\n"));
        assert!(has_rendered_frame("starting\r\nframe-rendered\r\n"));
    }
}
