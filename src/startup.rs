//! Opt-in, bounded GUI startup diagnostics without an additional runtime.
//! A failed OpenGL context is never retried in the same winit event loop.

use crate::{app::NodesApp, ui_polish};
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
    time::{Duration, Instant},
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

/// Windows GUI executables often have no attached stderr. Keep the latest
/// reported failure beside the existing local settings, never in the app ZIP.
fn record_error(message: &str) {
    eprintln!("{message}");
    if let Some(path) = ui_polish::settings_path().map(|p| p.with_file_name("startup-error.log"))
        && let Some(parent) = path.parent()
        && fs::create_dir_all(parent).is_ok()
    {
        let _ = fs::write(
            path,
            format!(
                "NODES {} / {} {}\n{message}\n",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH
            ),
        );
    }
}

pub(crate) fn fail(message: &str) -> ! {
    record_error(message);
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
    let report = probe_path.map(|path| {
        Rc::new(
            ProbeReport::new(&path, args.software)
                .unwrap_or_else(|error| fail(&format!("Cannot create startup report: {error}"))),
        )
    });
    let creator_report = report.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("NODES · Geometry Studio")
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
            let inner = NodesApp::new(cc, args.open_file, args.screenshot);
            let app: Box<dyn eframe::App> = if let Some(report) = creator_report {
                let _ = report.record("app-created");
                Box::new(ProbeApp {
                    inner,
                    report,
                    requested: false,
                })
            } else {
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
        record_error(&message);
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
            r"C:\\Users\\Taro\\Documents\\日本語 作品.morph",
            r"C:\\Users\\Taro\\Documents\\space in name.MORPH",
            r"\\\\server\\共有 フォルダー\\作品.morph",
            "存在しない 作品.morph",
        ] {
            let parsed = GuiArgs::parse(&args(&[path])).unwrap();
            assert_eq!(parsed.open_file.as_deref(), Some(Path::new(path)));
        }
        let parsed = GuiArgs::parse(&args(&[
            "--compact-window",
            r"C:\\作品 フォルダー\\サンプル.morph",
            "--software-rendering",
        ]))
        .unwrap();
        assert!(parsed.compact && parsed.software);
        assert_eq!(
            parsed.open_file.as_deref(),
            Some(Path::new(r"C:\\作品 フォルダー\\サンプル.morph"))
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

    #[test]
    fn startup_evidence_requires_exact_marker() {
        assert!(!has_rendered_frame("starting\napp-created\n"));
        assert!(!has_rendered_frame("error: frame-rendered\n"));
        assert!(has_rendered_frame("starting\r\nframe-rendered\r\n"));
    }
}
