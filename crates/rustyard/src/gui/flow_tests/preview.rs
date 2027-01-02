mod diff;
mod driver;
mod manifest;
mod matrix;

mod capture;
mod scenarios;
mod screens;

mod doctor;

use screens::Screen;

use super::*;
use clap::{Parser, ValueEnum};
use iced::advanced::{
    Layout, Renderer as _, Shell, clipboard, layout,
    renderer::{Headless, Style},
    widget::Tree,
};
use iced::{Event, Point, Rectangle, Size};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufWriter, Write};
use visual::Geometry;

#[derive(Clone, Copy, ValueEnum)]
enum Scenario {
    LanguageSwitch,
    BatchCancel,
    MissingButton,
    BlockedAction,
    Timeout,
    All,
}

#[derive(Parser)]
#[command(
    name = "cargo xtask gui-preview",
    after_help = "--out DIR   Write a new run under DIR (default target/gui-preview).\n--json      Print only one JSON result to stdout.\nExample: cargo xtask gui-preview --screen card --app ripgrep --locale ja --step scroll:500 --json"
)]
struct Options {
    #[arg(long, help = "List screens, locales, steps and bundled app IDs", exclusive = true)]
    list: bool,
    #[arg(long, value_enum, conflicts_with = "scenario")]
    screen: Option<Screen>,
    #[arg(long, requires = "screen", help = "Bundled app ID for card (default ripgrep)")]
    app: Option<String>,
    #[arg(
        long,
        requires = "screen",
        conflicts_with = "app",
        value_name = "FILE.toml",
        help = "Preview a local app manifest on the card screen without release data"
    )]
    manifest: Option<PathBuf>,
    #[arg(long, requires = "screen", help = "Search text (default grep)")]
    query: Option<String>,
    #[arg(
        long,
        requires = "screen",
        help = "Repeat to interact after a frame: click:LABEL, at:X,Y, scroll:PIXELS, f1, escape, back or cancel"
    )]
    step: Vec<String>,
    #[arg(long, requires = "screen", value_name = "LABEL", value_parser = clap::builder::NonEmptyStringValueParser::new(), help = "Reveal and crop a label on the final screen")]
    capture: Option<String>,
    #[arg(long, requires = "capture", value_parser = clap::value_parser!(u32).range(1..), help = "Select a repeated label in layout order, starting at 1")]
    occurrence: Option<u32>,
    #[arg(
        long,
        requires = "capture",
        help = "Crop the enclosing widget N levels up instead of just its label"
    )]
    parent: Option<u8>,
    #[arg(long, requires = "capture", help = "Crop margin in logical pixels (default 6)")]
    padding: Option<u16>,
    #[arg(long, value_enum, help = "Run a regression scenario (default language-switch)")]
    scenario: Option<Scenario>,
    #[arg(long, visible_alias = "locale", default_value = "ru-RU", value_parser = parse_system)]
    system: Locale,
    #[arg(long, default_value = "dark", value_parser = parse_theme)]
    theme: ThemeChoice,
    #[arg(long, help = "Annotate text overflow, overlap and window clipping")]
    doctor: bool,
    #[arg(
        long,
        requires = "doctor",
        help = "Fail after saving the report if any layout issues were found"
    )]
    fail_on_issues: bool,
    #[arg(long, default_value = "860x560", value_parser = parse_size)]
    size: Size,
    #[arg(long, default_value = "1", value_parser = parse_scale)]
    scale: f32,
    #[arg(long)]
    matrix: bool,
    #[arg(long, default_value = "2000", value_parser = clap::value_parser!(u64).range(1..=60000))]
    timeout_ms: u64,
    #[arg(long)]
    compare: Option<PathBuf>,
    #[arg(
        long,
        value_name = "RUN_OR_PNG",
        conflicts_with = "compare",
        help = "Compare every frame with a completed run or the final frame with a PNG"
    )]
    diff: Option<PathBuf>,
    #[arg(
        long,
        requires = "diff",
        help = "Ignore per-channel differences up to N (0–255, default 0)",
        value_name = "N"
    )]
    tolerance: Option<u8>,
    #[arg(
        long,
        requires = "diff",
        help = "Fail after writing the full report if any pixels changed"
    )]
    fail_on_diff: bool,
}

fn parse_system(tag: &str) -> Result<Locale, String> {
    Locale::from_tag(tag).ok_or_else(|| format!("unsupported system locale: {tag}"))
}

fn parse_theme(theme: &str) -> Result<ThemeChoice, String> {
    match theme {
        "light" => Ok(ThemeChoice::Light),
        "dark" => Ok(ThemeChoice::Dark),
        _ => Err("expected light or dark".into()),
    }
}

fn parse_size(s: &str) -> Result<Size, String> {
    let dimensions = s
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)));
    match dimensions {
        Some((w @ 860..=2560, h @ 560..=1600)) => Ok(Size::new(w as f32, h as f32)),
        _ => Err("expected WIDTHxHEIGHT from 860x560 to 2560x1600".into()),
    }
}

fn parse_scale(s: &str) -> Result<f32, String> {
    match s.parse::<f32>() {
        Ok(v) if (0.5..=2.0).contains(&v) => Ok(v),
        _ => Err("expected scale between 0.5 and 2".into()),
    }
}

pub(in crate::gui) fn require_live(effect: &str) {
    assert!(
        std::env::var_os("RUSTYARD_PREVIEW_OUT").is_none(),
        "preview blocked {effect}"
    );
}

struct Run {
    out: PathBuf,
    opts: Options,
    doctor: doctor::Report,
    manifest: Option<Value>,
    index: Arc<Index>,
    renderer: iced::Renderer,
    tree: Tree,
    size: Size,
    geometry: Geometry,
    events: fs::File,
    frames: Vec<String>,
    history_cleared: bool,
}

fn write_json(path: PathBuf, value: &Value) -> Result<(), String> {
    fs::write(&path, serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[test]
fn run() -> Result<(), String> {
    let Some(dir) = std::env::var_os("RUSTYARD_PREVIEW_OUT") else {
        return Ok(());
    };
    let out = PathBuf::from(dir);
    let home = out.join("home");
    if !out.is_absolute()
        || std::env::var_os("RUSTYARD_HOME").as_deref() != Some(home.as_os_str())
        || !home.is_dir()
        || home.read_dir().map_err(|e| e.to_string())?.next().is_some()
        || out.join("success.json").exists()
    {
        return Err("expected a fresh isolated GUI preview directory".into());
    }
    let raw = std::env::var("RUSTYARD_PREVIEW_ARGS").map_err(|e| e.to_string())?;
    let args: Vec<String> = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let opts = match Options::try_parse_from(std::iter::once("gui-preview".to_string()).chain(args)) {
        Ok(o) => o,
        Err(e) if e.kind() == clap::error::ErrorKind::DisplayHelp => {
            println!("{e}");
            return write_json(out.join("success.json"), &json!({"ok":true,"help":e.to_string()}));
        }
        Err(e) => {
            fs::write(out.join("events.jsonl"), json!({"error":e.to_string()}).to_string())
                .map_err(|e| e.to_string())?;
            return Err(e.to_string());
        }
    };
    let started = Instant::now();
    let index = Arc::new(Index::parse(registry::bundled().as_bytes()).map_err(|e| e.to_string())?);
    if opts.list {
        let catalog = screens::catalog(&index);
        println!("{}", serde_json::to_string_pretty(&catalog).map_err(|e| e.to_string())?);
        return write_json(out.join("success.json"), &catalog);
    }
    let mut runner = Run::new(index, opts, out)?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runner.execute())).unwrap_or_else(|e| {
        Err(e
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or("preview panicked".into()))
    });
    if let Err(reason) = result {
        let last = runner.frames.last().map(|n| runner.out.join(format!("{n}.png")));
        runner.log(runner.report(json!({"error":reason,"last":runner.frames.last()})))?;
        return Err(format!(
            "{reason}. Last frame: {}",
            last.as_deref()
                .map_or_else(|| "none".into(), |p| p.display().to_string())
        ));
    }
    let ms = started.elapsed().as_millis();
    println!("{} frames in {ms} ms", runner.frames.len());
    let report = runner.report(json!({"frames":runner.frames,"elapsed_ms":ms}));
    write_json(runner.out.join("success.json"), &report)
}

impl Run {
    fn report(&self, mut report: Value) -> Value {
        if let Some(manifest) = &self.manifest {
            report["manifest"] = manifest.clone();
        }
        report
    }

    fn new(index: Arc<Index>, opts: Options, out: PathBuf) -> Result<Self, String> {
        Ok(Self {
            size: opts.size,
            geometry: Geometry::default(),
            opts,
            doctor: doctor::Report::default(),
            manifest: None,
            index,
            renderer: visual::software_renderer(),
            tree: Tree::empty(),
            events: fs::File::create_new(out.join("events.jsonl")).map_err(|e| e.to_string())?,
            frames: Vec::new(),
            history_cleared: false,
            out,
        })
    }

    fn execute(&mut self) -> Result<(), String> {
        if self.opts.matrix != matches!(self.opts.scenario, Some(Scenario::All)) {
            return Err("use --scenario all and --matrix together".into());
        }
        let pixel_diff = self.opts.diff.is_some();
        if let Some(dir) = self.opts.compare.as_mut().or(self.opts.diff.as_mut()) {
            if dir.is_relative() {
                *dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(&*dir);
            }
            if pixel_diff && !dir.is_dir() {
                if !dir.is_file() {
                    return Err(format!("missing reference run or PNG: {}", dir.display()));
                }
            } else if !dir.join("success.json").is_file() {
                return Err(format!("missing completed reference run: {}", dir.display()));
            }
        }
        if let Some(screen) = self.opts.screen {
            self.single(screen)?;
            if let Some(label) = &self.opts.capture {
                self.crop(label)?;
            }
        } else {
            match self.opts.scenario.unwrap_or(Scenario::LanguageSwitch) {
                Scenario::LanguageSwitch => self.language_switch()?,
                Scenario::BatchCancel => self.batch_cancel()?,
                Scenario::MissingButton | Scenario::BlockedAction | Scenario::Timeout => self.failure_probe()?,
                Scenario::All => matrix::render(self)?,
            }
        }
        if self.opts.doctor {
            self.doctor.finish(&self.out, self.opts.fail_on_issues)?;
        }
        if let Some(dir) = &self.opts.compare {
            let previous = read_json(dir.join("success.json"))?;
            if previous["frames"] != json!(self.frames) {
                return Err("reference frame list differs".into());
            }
        }
        if let Some(reference) = &self.opts.diff {
            diff::report(
                &self.out,
                &self.frames,
                reference,
                self.opts.tolerance.unwrap_or(0),
                self.opts.fail_on_diff,
            )?;
        }
        Ok(())
    }

    fn app(&mut self, system: Locale, theme: ThemeChoice, size: Size) -> Rustyard {
        self.tree = Tree::empty();
        self.size = size;
        let mut paths = Paths::under(self.out.join("home"));
        paths.data = PathBuf::from("/fixtures/Rustyard (test)");
        paths.bin = paths.data.join("bin");
        paths.isolated = true;
        let config = Config {
            theme,
            oxidize_seen: true,
            ..Config::default()
        };
        let host = Host::with_managers(rustyard_core::platform::Platform::current().unwrap(), vec![]);
        let mut app = Rustyard::initial_state(paths, config, system, host, self.index.clone(), vec![], None);
        app.frames = 2;
        app.width = size.width;
        app
    }

    fn log(&mut self, event: Value) -> Result<(), String> {
        writeln!(self.events, "{event}").map_err(|e| e.to_string())
    }
}

fn read_json(path: PathBuf) -> Result<Value, String> {
    let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}
